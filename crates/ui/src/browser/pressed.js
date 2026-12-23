// Tells the window that the page was pressed. The application hears nothing of clicks on the native view, so without this the
// field typed in last would keep the focus and take the page's paste and other shortcuts.
window.addEventListener("mousedown", () => window.ipc.postMessage("pressed"), true);
