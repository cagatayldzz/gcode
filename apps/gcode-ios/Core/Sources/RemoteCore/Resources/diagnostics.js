// Added to a previewed page before its own scripts: reports what it writes to the console, its errors and its requests to the
// app. Only addresses, statuses and console text are reported, never headers or bodies, and the app hides what looks secret.
(() => {
  const handler = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.diagnostics;
  if (!handler) return;
  const report = (kind, level, text) => handler.postMessage({ kind, level, text: String(text).slice(0, 4000) });
  const written = (value) => {
    if (typeof value === "string") return value;
    if (value instanceof Error) return value.stack || String(value);
    try {
      return JSON.stringify(value);
    } catch {
      return String(value);
    }
  };

  for (const level of ["log", "info", "warn", "error", "debug"]) {
    const original = console[level].bind(console);
    console[level] = (...values) => {
      report("console", level, values.map(written).join(" "));
      original(...values);
    };
  }

  // Listening in the capture phase also hears files that failed to load, which do not bubble.
  window.addEventListener(
    "error",
    (event) => {
      const element = event.target;
      if (element && element !== window) report("network", "error", `Failed to load ${element.src || element.href || element.tagName}`);
      else report("console", "error", `${event.message} (${event.filename}:${event.lineno})`);
    },
    true,
  );
  window.addEventListener("unhandledrejection", (event) => report("console", "error", `Unhandled rejection: ${written(event.reason)}`));

  const ended = (method, address, status, started) =>
    report("network", status >= 200 && status < 400 ? "info" : "error", `${method} ${address} → ${status || "failed"} (${Math.round(performance.now() - started)} ms)`);

  const nativeFetch = window.fetch;
  window.fetch = function (input, init) {
    const method = (init && init.method) || (input && input.method) || "GET";
    const address = (input && input.url) || String(input);
    const started = performance.now();
    const answer = nativeFetch.call(this, input, init);
    answer.then(
      (response) => ended(method, address, response.status, started),
      () => ended(method, address, 0, started),
    );
    return answer;
  };

  const open = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function (method, address, ...rest) {
    let started = 0;
    this.addEventListener("loadstart", () => (started = performance.now()));
    this.addEventListener("loadend", () => ended(method, address, this.status, started));
    return open.call(this, method, address, ...rest);
  };

  const Socket = window.WebSocket;
  window.WebSocket = class extends Socket {
    constructor(...values) {
      super(...values);
      this.addEventListener("open", () => report("network", "info", `WebSocket ${this.url} opened`));
      this.addEventListener("close", (event) => report("network", "info", `WebSocket ${this.url} closed (${event.code})`));
      this.addEventListener("error", () => report("network", "error", `WebSocket ${this.url} failed`));
    }
  };
})();
