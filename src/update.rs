//! Keeps the app up to date from its releases on GitHub.
use crate::lyrics::sources::agent;
use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// By the project's number, which stays the same when it's renamed.
const LATEST: &str = match option_env!("LYRISLE_TEST_SERVER") {
    // Only for a build made to try this out
    Some(_) => "http://127.0.0.1:8123/latest.json",
    None => "https://api.github.com/repositories/1513551374/releases/latest",
};
/// Where its files may come from.
const FILES: &str = if option_env!("LYRISLE_TEST_SERVER").is_some() { "http://127.0.0.1:8123/" } else { "https://github.com/defend3/" };
const NAME: &str = "lyrisle.exe";
const HERE: &str = env!("CARGO_PKG_VERSION");
const EVERY: Duration = Duration::from_secs(6 * 3600);

/// "v2.10.1" as numbers. Anything else, like a test version, isn't one to update to.
fn numbers(tag: &str) -> Option<[u32; 3]> {
    let all: Vec<u32> = tag.trim_start_matches('v').split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    all.try_into().ok()
}

struct Release {
    version: String,
    url: String,
    /// What the file has to add up to, in hexadecimal.
    sum: String,
}

/// The release, if it's newer than this one and has the app in it.
fn newer(release: &Value, here: &str, files: &str) -> Result<Option<Release>> {
    let tag = release["tag_name"].as_str().context("no version")?;
    if release["draft"] == true || release["prerelease"] == true || numbers(tag) <= numbers(here) {
        return Ok(None);
    }
    // The release can be up a moment before its file is
    let Some(file) = release["assets"].as_array().into_iter().flatten().find(|a| a["name"] == NAME && a["state"].as_str().is_none_or(|s| s == "uploaded")) else { return Ok(None) };
    let url = file["browser_download_url"].as_str().unwrap_or_default();
    ensure!(url.starts_with(files), "it's from somewhere else");
    let sum = file["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).filter(|d| d.len() == 64).context("no checksum")?;
    Ok(Some(Release { version: tag.trim_start_matches('v').into(), url: url.into(), sum: sum.to_lowercase() }))
}

fn adds_up(bytes: &[u8], sum: &str) -> bool {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>() == sum
}

fn folder() -> PathBuf {
    crate::cache::dir("LOCALAPPDATA").join("update")
}

/// Fetches a newer version, and gives where it is.
fn fetch(latest: &str, files: &str) -> Result<Option<PathBuf>> {
    let mut res = agent().get(latest).header("Accept", "application/vnd.github+json").call()?;
    match res.status().as_u16() {
        200 => {}
        // Nothing has been released
        404 => return Ok(None),
        code => bail!("HTTP {code}"),
    }
    let release: Value = serde_json::from_str(&res.body_mut().read_to_string()?)?;
    let Some(new) = newer(&release, HERE, files)? else {
        // Whatever is there has been put in by now
        let _ = std::fs::remove_dir_all(folder());
        return Ok(None);
    };
    let to = folder().join(format!("lyrisle-{}.exe", new.version));
    if std::fs::read(&to).is_ok_and(|b| adds_up(&b, &new.sum)) {
        return Ok(Some(to));
    }
    // The usual limit of a few seconds is for lyrics, not for this
    let mut res = agent().get(&new.url).config().timeout_global(Some(Duration::from_secs(600))).build().call()?;
    ensure!(res.status().as_u16() == 200, "HTTP {}", res.status());
    let bytes = res.body_mut().with_config().limit(64 << 20).read_to_vec()?;
    ensure!(adds_up(&bytes, &new.sum), "the download is damaged");
    let _ = std::fs::remove_dir_all(folder());
    std::fs::create_dir_all(folder())?;
    let part = to.with_extension("part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, &to)?;
    Ok(Some(to))
}

#[derive(Clone, Default, PartialEq)]
pub enum State {
    #[default]
    Unknown,
    Checking,
    Newest,
    Failed,
    Ready(PathBuf),
    /// The new version is starting, and will tell this one to quit.
    Starting,
}

#[derive(Default)]
struct Shared {
    on: bool,
    /// Asked for with the button.
    now: bool,
    state: State,
}

/// Looks for new versions on a thread of its own.
#[derive(Clone, Default)]
pub struct Updates(Arc<Mutex<Shared>>);

impl Updates {
    pub fn start(on: bool) -> Self {
        let me = Self::default();
        me.0.lock().unwrap().on = on;
        let it = me.clone();
        std::thread::spawn(move || {
            // Starting up comes first
            let mut next = Instant::now() + Duration::from_secs(15);
            loop {
                std::thread::sleep(Duration::from_millis(500));
                {
                    let mut s = it.0.lock().unwrap();
                    if matches!(s.state, State::Ready(_) | State::Starting) || !(s.now || (s.on && Instant::now() >= next)) {
                        continue;
                    }
                    s.now = false;
                    s.state = State::Checking;
                }
                let state = match fetch(LATEST, FILES) {
                    Ok(Some(path)) => State::Ready(path),
                    Ok(None) => State::Newest,
                    Err(_) => State::Failed,
                };
                // Without internet it tries again sooner
                next = Instant::now() + if state == State::Failed { EVERY / 12 } else { EVERY };
                it.0.lock().unwrap().state = state;
            }
        });
        me
    }

    pub fn set(&self, on: bool) {
        self.0.lock().unwrap().on = on;
    }

    pub fn check(&self) {
        self.0.lock().unwrap().now = true;
    }

    pub fn state(&self) -> State {
        self.0.lock().unwrap().state.clone()
    }

    /// Starts the new version, which then replaces this one.
    pub fn put_in(&self, quiet: bool) {
        let mut s = self.0.lock().unwrap();
        let State::Ready(path) = &s.state else { return };
        let started = std::process::Command::new(path).args(quiet.then_some("--quiet")).spawn().is_ok();
        s.state = if started { State::Starting } else { State::Failed };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_newer_versions_count() {
        let sum = "a".repeat(64);
        let release = |tag: &str| json!({ "tag_name": tag, "assets": [
            { "name": "lyrisle.js", "browser_download_url": "https://github.com/defend3/x/lyrisle.js", "digest": "" },
            { "name": NAME, "browser_download_url": "https://github.com/defend3/x/lyrisle.exe", "digest": format!("sha256:{sum}"), "state": "uploaded" } ] });
        let found = |r: &Value| newer(r, "2.9.4", FILES).map(|n| n.map(|n| n.version));
        assert_eq!(found(&release("v2.10.0")).unwrap().unwrap(), "2.10.0");
        for old in ["v2.9.4", "v2.9.3", "v1.20.0", "nightly", "v3.0.0-beta"] {
            assert!(found(&release(old)).unwrap().is_none(), "{old}");
        }
        let mut r = release("v3.0.0");
        r["prerelease"] = true.into();
        assert!(found(&r).unwrap().is_none());
        // Without the app in it, from elsewhere, or without a checksum
        assert!(found(&json!({ "tag_name": "v3.0.0", "assets": [] })).unwrap().is_none());
        let mut r = release("v3.0.0");
        r["assets"][1]["browser_download_url"] = "https://github.com.example.org/lyrisle.exe".into();
        assert!(found(&r).is_err());
        let mut r = release("v3.0.0");
        r["assets"][1]["digest"] = Value::Null;
        assert!(found(&r).is_err());
        assert!(adds_up(b"abc", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad") && !adds_up(b"abd", &sum));
    }
}
