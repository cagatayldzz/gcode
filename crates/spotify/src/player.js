// Runs Spotify's Web Playback SDK and reports to the app. The app calls start, supplyToken and control.
(() => {
  let player = null;
  let supply = null;
  const send = (message) => window.ipc.postMessage(JSON.stringify(message));
  const fail = (code) => ({ message }) => send({ kind: "error", code, message });

  // What the app shows, from the state object of the SDK.
  const report = (state) => {
    const track = state && state.track_window.current_track;
    if (!track) return send({ kind: "idle" });
    send({
      kind: "state",
      playing: !state.paused,
      title: track.name,
      artist: track.artists.map((artist) => artist.name).join(", "),
      album: track.album.name,
      cover: (track.album.images[0] || {}).url || "",
      position_ms: Math.round(state.position),
      duration_ms: Math.round(state.duration),
      shuffle: state.shuffle,
      repeat: state.repeat_mode,
      uri: track.uri,
    });
  };

  window.start = (name, volume) => {
    if (player) return;
    player = new Spotify.Player({
      name,
      volume: volume / 100,
      // The SDK asks whenever it needs a token; the app answers with supplyToken.
      getOAuthToken: (callback) => {
        supply = callback;
        send({ kind: "token" });
      },
    });
    player.addListener("ready", ({ device_id }) => send({ kind: "ready", device: device_id }));
    player.addListener("not_ready", () => send({ kind: "offline" }));
    player.addListener("player_state_changed", report);
    player.addListener("initialization_error", fail("initialization_error"));
    player.addListener("authentication_error", fail("authentication_error"));
    player.addListener("account_error", fail("account_error"));
    player.addListener("playback_error", fail("playback_error"));
    player.addListener("autoplay_failed", () => send({ kind: "error", code: "autoplay_failed", message: "" }));
    player.connect();
  };

  window.supplyToken = (token) => {
    if (supply) supply(token);
    supply = null;
  };

  window.control = (action, value) => {
    if (!player) return;
    if (action === "toggle") player.togglePlay();
    else if (action === "next") player.nextTrack();
    else if (action === "previous") player.previousTrack();
    else if (action === "volume") player.setVolume(value / 100);
    else if (action === "disconnect") player.disconnect();
  };

  window.onSpotifyWebPlaybackSDKReady = () => send({ kind: "loaded" });
  const sdk = document.createElement("script");
  sdk.src = "https://sdk.scdn.co/spotify-player.js";
  sdk.onerror = () => send({ kind: "error", code: "load_error", message: "" });
  document.addEventListener("DOMContentLoaded", () => document.body.appendChild(sdk));
})();
