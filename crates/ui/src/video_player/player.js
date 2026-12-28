// The controls of the video player. The window is told what only it can do through `window.ipc`.
"use strict";

// How far one press of an arrow key goes, and how long the buttons above the video stay without the pointer moving.
const SKIP_SECONDS = 10;
const IDLE_AFTER = 2500;

const byId = (id) => document.getElementById(id);
const video = byId("video");
const tell = (message) => window.ipc.postMessage(message);

// Shows the buttons above the video again and hides them after a rest, but never while the video is paused.
let resting;
function wake() {
  document.body.classList.remove("idle");
  clearTimeout(resting);
  resting = setTimeout(() => {
    if (!video.paused && !document.querySelector("#top:hover")) {
      document.body.classList.add("idle");
    }
  }, IDLE_AFTER);
}

const toggle = () => (video.paused ? video.play() : video.pause());
const skip = (seconds) => (video.currentTime = Math.min(Math.max(video.currentTime + seconds, 0), video.duration || 0));

// What only the window can do; playing, seeking, sound and speed are the system's own controls. A click leaves the keyboard on the
// page, so that Space keeps meaning play and pause.
const actions = {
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

video.addEventListener("play", wake);
video.addEventListener("pause", wake);
// A format the system cannot decode is offered to another program.
video.addEventListener("error", () => (byId("failed").hidden = false));

const keys = {
  " ": toggle,
  k: toggle,
  ArrowLeft: () => skip(-SKIP_SECONDS),
  ArrowRight: () => skip(SKIP_SECONDS),
  ArrowUp: () => (video.volume = Math.min(video.volume + 0.1, 1)),
  ArrowDown: () => (video.volume = Math.max(video.volume - 0.1, 0)),
  m: () => (video.muted = !video.muted),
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

wake();
