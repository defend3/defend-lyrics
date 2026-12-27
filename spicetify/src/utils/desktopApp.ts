/**
 * The link to defend lyrics, the desktop app that shows lyrics over games. The app listens on this
 * PC only. It's told what's playing and its lyrics, and its buttons are pressed here.
 */
import Global from "../components/Global/Global.ts";
import { SpotifyPlayer } from "../components/Global/SpotifyPlayer.ts";
import { CONFIG } from "./config.ts";
import { LoadLyrics, RefreshLyrics } from "./Lyrics/fetchLyrics.ts";
import { $currentLyricsData } from "./stores.ts";

let socket: WebSocket | null = null;
/** The song whose lyrics were last asked for. */
let lyricsFor: string | undefined;

function send(message: object): void {
  if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify(message));
}

/** Covers come as "spotify:image:<id>", which only Spotify can open. */
function coverUrl(): string | undefined {
  const cover = SpotifyPlayer.GetCover("large") ?? SpotifyPlayer.GetCover("standard");
  return cover?.replace("spotify:image:", "https://i.scdn.co/image/");
}

function sendState(): void {
  const uri = SpotifyPlayer.GetUri();
  if (!uri || !socket) return;
  const player = Spicetify.Player as any;
  send({
    type: "state",
    uri,
    title: SpotifyPlayer.GetName() ?? "",
    artist: (SpotifyPlayer.GetArtists() ?? []).map((a) => a.name).join(", "),
    album: SpotifyPlayer.GetAlbumName() ?? "",
    cover: coverUrl(),
    duration: SpotifyPlayer.GetDuration(),
    position: player.getProgress(),
    playing: player.isPlaying(),
    shuffle: player.getShuffle(),
    repeat: player.getRepeat(),
    volume: player.getVolume(),
  });
  if (lyricsFor !== uri) void sendLyrics(uri);
}

async function sendLyrics(uri: string): Promise<void> {
  lyricsFor = uri;
  const show = (lyrics: any) => {
    if (SpotifyPlayer.GetUri() === uri) send({ type: "lyrics", uri, lyrics });
  };
  show(await LoadLyrics(uri, show).catch((): null => null));
}

function press({ cmd, value }: { cmd: string; value?: any }): void {
  const player = Spicetify.Player as any;
  if (cmd === "sync") return sendState();
  if (cmd === "refresh") {
    const uri = SpotifyPlayer.GetUri();
    if (uri) void RefreshLyrics().then(() => sendLyrics(uri));
    return;
  }
  if (cmd === "toggle") player.togglePlay();
  else if (cmd === "next") player.next();
  else if (cmd === "previous") player.back();
  else if (cmd === "seek") player.seek(value);
  else if (cmd === "shuffle") player.setShuffle(value);
  else if (cmd === "repeat") player.setRepeat(value);
  else if (cmd === "volume") player.setVolume(value);
}

function connect(): void {
  const ws = new WebSocket(CONFIG.desktopApp.url);
  ws.onopen = () => {
    socket = ws;
    lyricsFor = undefined;
    sendState();
  };
  ws.onmessage = (event) => press(JSON.parse(event.data));
  ws.onclose = () => {
    if (socket === ws) socket = null;
    setTimeout(connect, CONFIG.desktopApp.retryMs);
  };
}

export function InitDesktopApp(): void {
  connect();
  Global.Event.listen("playback:songchange", sendState);
  Global.Event.listen("playback:playpause", sendState);
  // A song's lyrics can be swapped from the settings while it plays
  $currentLyricsData.listen((saved) => {
    if (!socket || !saved.startsWith("{")) return;
    const lyrics = JSON.parse(saved);
    if (lyrics.uri === SpotifyPlayer.GetUri()) send({ type: "lyrics", uri: lyrics.uri, lyrics });
  });
}
