//! The link to defend inside Spotify. defend connects here and sends what's playing and its lyrics,
//! and takes button presses back. Only pages of the Spotify app may connect, and only from this PC.
use crate::lyrics::{sources::Meta, Lyrics};
use crate::player::{Command, Now};
use serde_json::{json, Value};
use std::net::{TcpListener, TcpStream};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::{Error, Message};

pub const PORT: u16 = 47835;
const SPOTIFY: &str = "https://xpui.app.spotify.com";

#[derive(Default)]
pub struct Link {
    pub now: Option<Now>,
    pub cover: Option<String>,
    /// The track the lyrics are for. No lyrics means defend found none.
    pub lyrics: Option<(String, Option<Lyrics>)>,
    /// Counts the lyrics sent, so changed ones for the same song are noticed.
    pub sent: u64,
    out: Option<mpsc::Sender<Command>>,
    /// Counts the connections: only the latest one's end matters.
    visit: u64,
}

pub type Shared = Arc<Mutex<Link>>;

impl Link {
    pub fn linked(&self) -> bool {
        self.now.as_ref().is_some_and(|n| n.at.elapsed() < Duration::from_secs(8))
    }

    /// Whether defend took the press.
    pub fn send(&self, c: Command) -> bool {
        self.linked() && self.out.as_ref().is_some_and(|o| o.send(c).is_ok())
    }
}

pub fn serve(link: Shared, port: u16) {
    let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) else { return };
    for stream in listener.incoming().flatten() {
        let link = link.clone();
        std::thread::spawn(move || {
            let mut visit = 0;
            let _ = talk(stream, &link, &mut visit);
            let mut l = link.lock().unwrap();
            if visit != 0 && l.visit == visit {
                // Spotify has closed, or turned defend off
                (l.now, l.out) = (None, None);
            }
        });
    }
}

#[allow(clippy::result_large_err)]
fn only_spotify(req: &Request, res: Response) -> Result<Response, ErrorResponse> {
    if req.headers().get("origin").is_some_and(|o| o == SPOTIFY) {
        return Ok(res);
    }
    let mut no = ErrorResponse::new(None);
    *no.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
    Err(no)
}

fn talk(stream: TcpStream, link: &Shared, visit: &mut u64) -> anyhow::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut ws = tungstenite::accept_hdr(stream, only_spotify).map_err(|e| anyhow::anyhow!("{e}"))?;
    ws.get_ref().set_read_timeout(Some(Duration::from_millis(40)))?;
    let (tx, rx) = mpsc::channel();
    {
        let mut l = link.lock().unwrap();
        l.visit += 1;
        (*visit, l.out) = (l.visit, Some(tx));
    }
    let mut asked: Option<Instant> = None;
    loop {
        // defend answers rather than sending on its own, since timers in a hidden window run late
        if asked.is_none_or(|a| a.elapsed() > Duration::from_millis(900)) {
            asked = Some(Instant::now());
            ws.send(Message::text(r#"{"cmd":"sync"}"#))?;
        }
        match ws.read() {
            Ok(Message::Text(t)) => {
                if let Ok(v) = serde_json::from_str(&t) {
                    receive(&mut link.lock().unwrap(), &v);
                }
            }
            Ok(Message::Close(_)) => return Ok(()),
            Ok(_) => {}
            Err(Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(e.into()),
        }
        for c in rx.try_iter() {
            ws.send(Message::text(command(c).to_string()))?;
        }
    }
}

fn command(c: Command) -> Value {
    match c {
        Command::Previous => json!({"cmd": "previous"}),
        Command::Toggle => json!({"cmd": "toggle"}),
        Command::Next => json!({"cmd": "next"}),
        Command::Shuffle(on) => json!({"cmd": "shuffle", "value": on}),
        Command::Repeat(mode) => json!({"cmd": "repeat", "value": mode}),
        Command::Seek(s) => json!({"cmd": "seek", "value": (s * 1000.0).round()}),
        // f32 prints as 0.6200000047683716 otherwise
        Command::Volume(v) => json!({"cmd": "volume", "value": (v as f64 * 1000.0).round() / 1000.0}),
        Command::Refresh => json!({"cmd": "refresh"}),
    }
}

fn receive(link: &mut Link, v: &Value) {
    let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    match v["type"].as_str() {
        Some("lyrics") => {
            link.lyrics = Some((text("uri"), Lyrics::from_defend(&v["lyrics"])));
            link.sent += 1;
        }
        Some("state") if v["uri"].is_string() => {
            link.cover = v["cover"].as_str().filter(|c| c.starts_with("https://")).map(String::from);
            link.now = Some(Now {
                key: text("uri"),
                song: Meta { title: text("title"), artist: text("artist"), album: text("album"), duration: v["duration"].as_f64().unwrap_or(0.0) / 1000.0 },
                playing: v["playing"].as_bool().unwrap_or(false),
                position: v["position"].as_f64().unwrap_or(0.0) / 1000.0,
                at: Instant::now(),
                shuffle: v["shuffle"].as_bool(),
                repeat: v["repeat"].as_u64().map(|r| r.min(2) as u8),
                volume: v["volume"].as_f64().map(|v| v.clamp(0.0, 1.0) as f32),
                can_seek: true,
            });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tungstenite::client::IntoClientRequest;

    #[test]
    fn talks_with_spotify_and_nobody_else() {
        let link = Shared::default();
        let server = link.clone();
        std::thread::spawn(move || serve(server, 47999));
        std::thread::sleep(Duration::from_millis(100));
        let connect = |origin: &str| {
            let mut req = "ws://127.0.0.1:47999".into_client_request().unwrap();
            req.headers_mut().insert("origin", origin.parse().unwrap());
            tungstenite::client(req, TcpStream::connect("127.0.0.1:47999").unwrap())
        };
        assert!(connect("https://evil.example").is_err());
        let (mut ws, _) = connect(SPOTIFY).unwrap();
        ws.send(Message::text(r#"{"type":"state","uri":"spotify:track:1","title":"Care","artist":"b","duration":200000,"position":1500,"playing":true,"shuffle":true,"repeat":2,"volume":0.4}"#)).unwrap();
        ws.send(Message::text(r#"{"type":"lyrics","uri":"spotify:track:1","lyrics":{"Type":"Static","Lines":[{"Text":"Hi"}],"credit":{"name":"Spotify"}}}"#)).unwrap();
        std::thread::sleep(Duration::from_millis(150));
        {
            let l = link.lock().unwrap();
            let n = l.now.as_ref().unwrap();
            assert_eq!((n.song.title.as_str(), n.song.duration, n.shuffle, n.repeat, n.volume), ("Care", 200.0, Some(true), Some(2), Some(0.4)));
            assert_eq!(l.lyrics.as_ref().unwrap().1.as_ref().unwrap().lines[0].text(), "Hi");
            assert!(l.send(Command::Volume(0.5)));
        }
        let mut heard = vec![];
        while heard.last().is_none_or(|h: &String| h.contains("sync")) {
            heard.push(ws.read().unwrap().to_text().unwrap().to_string());
        }
        assert_eq!((heard[0].as_str(), heard.last().unwrap().as_str()), (r#"{"cmd":"sync"}"#, r#"{"cmd":"volume","value":0.5}"#));
        // Spotify closes: nothing is playing right away
        drop(ws);
        std::thread::sleep(Duration::from_millis(400));
        assert!(link.lock().unwrap().now.is_none());
    }
}
