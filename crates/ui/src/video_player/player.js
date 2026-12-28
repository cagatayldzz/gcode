// The controls of the video player. The window is told what only it can do through `window.ipc`.
"use strict";

// How far one press of a skip button or an arrow key goes, and how long the controls stay without the pointer moving.
const SKIP_SECONDS = 10;
const IDLE_AFTER = 2500;
const SPEEDS = [1, 1.25, 1.5, 2, 0.5];

const byId = (id) => document.getElementById(id);
const video = byId("video");
const seek = byId("seek");
const volume = byId("volume");
const tell = (message) => window.ipc.postMessage(message);

// Writes a time as m:ss, with hours in front when there are any.
function clock(seconds) {
  const whole = Math.max(0, Math.floor(seconds || 0));
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor(whole / 60) % 60;
  const rest = String(whole % 60).padStart(2, "0");
  return hours ? `${hours}:${String(minutes).padStart(2, "0")}:${rest}` : `${minutes}:${rest}`;
}

// Fills the track of a slider up to its value.
function fill(slider) {
  slider.style.setProperty("--filled", `${(slider.value / slider.max) * 100}%`);
}

// Shows the place in the video on the slider and beside it.
function showTime() {
  const length = Number.isFinite(video.duration) ? video.duration : 0;
  seek.value = length ? (video.currentTime / length) * seek.max : 0;
  fill(seek);
  byId("elapsed").textContent = clock(video.currentTime);
  byId("remaining").textContent = `-${clock(length - video.currentTime)}`;
}

// Shows the controls again and hides them after a rest, but never while the video is paused.
let resting;
function wake() {
  document.body.classList.remove("idle");
  clearTimeout(resting);
  resting = setTimeout(() => {
    if (!video.paused && !document.querySelector("#top:hover, #bottom:hover")) {
      document.body.classList.add("idle");
    }
  }, IDLE_AFTER);
}

const toggle = () => (video.paused ? video.play() : video.pause());
const skip = (seconds) => (video.currentTime = Math.min(Math.max(video.currentTime + seconds, 0), video.duration || 0));
const mute = () => (video.muted = !video.muted);

// The buttons. A click leaves the keyboard on the page, so that Space keeps meaning play and pause.
const actions = {
  play: toggle,
  back: () => skip(-SKIP_SECONDS),
  forward: () => skip(SKIP_SECONDS),
  mute,
  speed: () => (video.playbackRate = SPEEDS[(SPEEDS.indexOf(video.playbackRate) + 1) % SPEEDS.length]),
  loop: () => byId("loop").classList.toggle("on", (video.loop = !video.loop)),
  fullscreen: () => tell("fullscreen"),
  download: () => tell("download"),
  close: () => tell("close"),
  external: () => tell("external"),
};

for (const [id, action] of Object.entries(actions)) {
  byId(id).addEventListener("click", (event) => {
    action();
    event.currentTarget.blur();
  });
}

video.addEventListener("click", toggle);
video.addEventListener("dblclick", () => tell("fullscreen"));
video.addEventListener("play", () => {
  document.body.classList.add("playing");
  wake();
});
video.addEventListener("pause", () => {
  document.body.classList.remove("playing");
  wake();
});
video.addEventListener("timeupdate", showTime);
video.addEventListener("durationchange", showTime);
video.addEventListener("ratechange", () => (byId("speed").textContent = `${video.playbackRate}×`));
video.addEventListener("volumechange", () => {
  const silent = video.muted || video.volume === 0;
  document.body.classList.toggle("muted", silent);
  volume.value = silent ? 0 : video.volume;
  fill(volume);
});
video.addEventListener("loadedmetadata", () => {
  if (video.videoWidth) {
    byId("details").textContent = `${video.videoWidth} × ${video.videoHeight} · ${clock(video.duration)}`;
  }
});
// A format the system cannot decode is offered to another program.
video.addEventListener("error", () => (byId("failed").hidden = false));

seek.addEventListener("input", () => {
  video.currentTime = (seek.value / seek.max) * (video.duration || 0);
  fill(seek);
});
volume.addEventListener("input", () => {
  video.volume = Number(volume.value);
  video.muted = video.volume === 0;
});

const keys = {
  " ": toggle,
  k: toggle,
  ArrowLeft: actions.back,
  ArrowRight: actions.forward,
  ArrowUp: () => (video.volume = Math.min(video.volume + 0.1, 1)),
  ArrowDown: () => (video.volume = Math.max(video.volume - 0.1, 0)),
  m: mute,
  f: actions.fullscreen,
  Escape: actions.close,
};

document.addEventListener("keydown", (event) => {
  // Command+W closes the player, as it closes a tab; other shortcuts are left to the window.
  const closing = event.metaKey && event.key.toLowerCase() === "w";
  const action = closing ? actions.close : !event.metaKey && !event.ctrlKey && !event.altKey && keys[event.key];
  if (action) {
    event.preventDefault();
    action();
    wake();
  }
});
document.addEventListener("mousemove", wake);
document.addEventListener("contextmenu", (event) => event.preventDefault());

// The name of the file and the words of the interface come from the window, in its language.
fetch("labels")
  .then((response) => response.json())
  .then((labels) => {
    byId("title").textContent = labels.name;
    for (const element of document.querySelectorAll("[data-text]")) {
      element.textContent = labels[element.dataset.text];
    }
    for (const element of document.querySelectorAll("[data-title]")) {
      element.title = labels[element.dataset.title];
      element.setAttribute("aria-label", labels[element.dataset.title]);
    }
  });

fill(volume);
wake();
