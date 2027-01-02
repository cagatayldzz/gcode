// The assistant's cursor, drawn over a page so that the user can follow what is done there. Like `pageAct`, this function's source
// is sent through the debugger, so it must not use anything outside its own body.

// Draws one step. `request` holds the assistant's `name`, a `label`, where the cursor comes `from` and goes `to`, the `box` of the
// element worked on, the `marks` around what was looked at, and whether to show a `click`, a `sweep` over the page or a `flash`;
// `failed` turns the step red and `hidden` only hides or restores.
export function pageShow(request) {
  const COLOR = "#f97316";
  const FAILED = "#dc2626";
  // How long the cursor takes to move, and how long after a step its label and then the cursor itself stay.
  const MOVE = 300;
  const LABEL_STAYS = 4000;
  const CURSOR_STAYS = 30000;
  // Styles are set through the object model and animations through `animate`, which a page's content policy does not block.
  const make = (parent, style) => {
    const element = document.createElement("div");
    Object.assign(element.style, style);
    parent.append(element);
    return element;
  };

  let state = globalThis.agentCursor;
  if (request.hidden !== undefined) {
    if (state) state.host.style.display = request.hidden ? "none" : "block";
    if (request.hidden) return;
  }

  if (!state || !state.host.isConnected) {
    // The shadow root is closed and nothing takes the pointer, so neither snapshots, clicks nor the page's text see the overlay.
    const host = make(document.documentElement, {
      position: "fixed", inset: "0", width: "100vw", height: "100vh", margin: "0", padding: "0", border: "0",
      background: "transparent", overflow: "hidden", pointerEvents: "none", zIndex: "2147483647",
    });
    // A popover lies in the top layer, above the page's modal dialogs.
    host.setAttribute("popover", "manual");
    const root = host.attachShadow({ mode: "closed" });
    const box = make(root, { position: "absolute", border: `2px solid ${COLOR}`, borderRadius: "6px", background: "#f9731622", opacity: "0", boxSizing: "border-box" });
    const cursor = make(root, { position: "absolute", left: "0", top: "0", transition: `transform ${MOVE}ms cubic-bezier(.2,.8,.2,1), opacity 400ms` });
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("width", "26");
    svg.setAttribute("height", "26");
    svg.setAttribute("viewBox", "0 0 26 26");
    const arrow = document.createElementNS("http://www.w3.org/2000/svg", "path");
    arrow.setAttribute("d", "M2 2 L22 11 L13 13.5 L10 23 Z");
    arrow.setAttribute("fill", COLOR);
    arrow.setAttribute("stroke", "#fff");
    arrow.setAttribute("stroke-width", "2");
    arrow.setAttribute("stroke-linejoin", "round");
    svg.append(arrow);
    svg.style.display = "block";
    svg.style.filter = "drop-shadow(0 2px 4px #0006)";
    cursor.append(svg);
    const label = make(cursor, {
      position: "absolute", whiteSpace: "nowrap", maxWidth: "320px", overflow: "hidden", textOverflow: "ellipsis",
      padding: "4px 9px", borderRadius: "999px", background: COLOR, color: "#fff", font: "600 12px/16px system-ui, sans-serif",
      boxShadow: "0 2px 8px #0004", transition: "opacity 400ms",
    });
    state = { host, root, box, cursor, label, timers: [] };
    globalThis.agentCursor = state;
    // A new document starts where the cursor was before.
    const from = request.from || request.to || { x: innerWidth / 2, y: innerHeight / 2 };
    cursor.style.transform = `translate(${from.x}px, ${from.y}px)`;
    cursor.getBoundingClientRect();
  }

  const { host, root, box, cursor, label, timers } = state;
  host.style.display = "block";
  // Shown again at every step, which puts it above a dialog opened since the last one.
  if (host.showPopover) {
    if (host.matches(":popover-open")) host.hidePopover();
    host.showPopover();
  }
  timers.splice(0).forEach(clearTimeout);
  label.style.background = request.failed ? FAILED : COLOR;

  const to = request.to || { x: innerWidth / 2, y: innerHeight / 2 };
  cursor.style.transform = `translate(${to.x}px, ${to.y}px)`;
  cursor.style.opacity = "1";
  if (request.label) {
    label.textContent = `${request.name} · ${request.label}`;
    label.style.opacity = "1";
  }
  // The label turns to the other side near the right and bottom edges.
  const left = to.x > innerWidth - 340;
  const up = to.y > innerHeight - 70;
  Object.assign(label.style, { left: left ? "auto" : "18px", right: left ? "0" : "auto", top: up ? "-30px" : "26px" });

  if (request.box) {
    const { x, y, width, height } = request.box;
    Object.assign(box.style, { left: `${x - 3}px`, top: `${y - 3}px`, width: `${width + 6}px`, height: `${height + 6}px` });
    box.animate([{ opacity: 0 }, { opacity: 1, offset: 0.1 }, { opacity: 1, offset: 0.7 }, { opacity: 0 }], { duration: 1800 });
  }
  // Effects remove themselves when they end.
  const effect = (style, frames, options) => {
    const element = make(root, { position: "absolute", ...style });
    element.animate(frames, { fill: "both", ...options }).onfinish = () => element.remove();
  };
  for (const mark of request.marks || []) {
    effect({ left: `${mark.x}px`, top: `${mark.y}px`, width: `${mark.width}px`, height: `${mark.height}px`, border: `1px dashed ${COLOR}`, borderRadius: "4px", boxSizing: "border-box" },
      [{ opacity: 0 }, { opacity: 1, offset: 0.15 }, { opacity: 1, offset: 0.75 }, { opacity: 0 }], { duration: 1600 });
  }
  if (request.click) {
    for (const delay of [0, 150]) {
      effect({ left: `${to.x - 22}px`, top: `${to.y - 22}px`, width: "44px", height: "44px", border: `3px solid ${COLOR}`, borderRadius: "50%", boxSizing: "border-box" },
        [{ transform: "scale(.2)", opacity: 1 }, { transform: "scale(1.4)", opacity: 0 }], { duration: 600, delay });
    }
  }
  if (request.sweep) {
    effect({ left: "0", top: "0", width: "100%", height: "120px", background: "linear-gradient(transparent, #f9731633, transparent)" },
      [{ transform: "translateY(-120px)" }, { transform: `translateY(${innerHeight}px)` }], { duration: 900 });
  }
  if (request.flash) {
    effect({ inset: "0", border: `6px solid ${COLOR}`, boxSizing: "border-box" }, [{ opacity: 1 }, { opacity: 0 }], { duration: 700 });
  }

  timers.push(setTimeout(() => (label.style.opacity = "0"), LABEL_STAYS), setTimeout(() => (cursor.style.opacity = "0"), CURSOR_STAYS));
}
