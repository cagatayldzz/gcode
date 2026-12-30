// The part that runs inside a page, in a world of its own that the page's scripts cannot reach. The background worker sends this
// function's source through the debugger, so it must not use anything outside its own body.

// Does one thing to the page and returns `{ ok }` or `{ error }`. Elements found by a snapshot are kept under their number until
// the next snapshot, so that a later call can act on them.
export function pageAct(request) {
  const interactive = 'a[href],button,input,textarea,select,summary,[contenteditable=""],[contenteditable="true"],[onclick],' +
    '[tabindex]:not([tabindex="-1"]),[role=button],[role=link],[role=checkbox],[role=radio],[role=switch],[role=tab],' +
    '[role=menuitem],[role=option],[role=combobox],[role=textbox]';
  // The most elements of a snapshot and the most text of one `read`, so that one answer stays readable.
  const limit = 500;
  const textLimit = 20000;
  const clean = (text) => (text || "").replace(/\s+/g, " ").trim().slice(0, 100);
  const shown = (element) => element.getClientRects().length > 0 && getComputedStyle(element).visibility !== "hidden";

  // Open shadow trees and frames of the same origin are part of what the user sees.
  const walk = (root, visit) => {
    for (const element of root.querySelectorAll("*")) {
      visit(element);
      if (element.shadowRoot) walk(element.shadowRoot, visit);
      if (element.tagName === "IFRAME" && element.contentDocument) walk(element.contentDocument, visit);
    }
  };

  const nameOf = (element) => clean(element.getAttribute("aria-label") || element.labels?.[0]?.innerText || element.innerText ||
    element.getAttribute("placeholder") || element.getAttribute("title") || element.getAttribute("alt") || element.getAttribute("name"));

  const snapshot = () => {
    const found = [];
    const lines = [document.title, location.href];
    walk(document, (element) => {
      if (lines.length > limit || !shown(element)) return;
      if (/^H[1-4]$/.test(element.tagName)) lines.push(`## ${clean(element.innerText)}`);
      if (!element.matches(interactive)) return;
      found.push(element);
      let line = `[${found.length}] ${element.getAttribute("role") || element.tagName.toLowerCase()}`;
      if (element.type && element.tagName === "INPUT") line += `:${element.type}`;
      line += ` "${nameOf(element)}"`;
      // A password is never read back. The value of a checkbox or radio is what a form would send, "on" even when unchecked, which
      // reads as its state; `checked` below says that.
      if ("value" in element && element.value && !["password", "checkbox", "radio"].includes(element.type) && element.tagName !== "BUTTON") {
        line += ` value="${clean(element.value)}"`;
      }
      if (element.checked) line += " checked";
      if (element.disabled) line += " disabled";
      lines.push(line);
    });
    if (lines.length > limit) lines.push("… more elements; scroll or use `read`.");
    globalThis.agentElements = found;
    return lines.join("\n");
  };

  const element = () => {
    const found = (globalThis.agentElements || [])[request.ref - 1];
    if (!found || !found.isConnected) throw new Error("No element has that ref now; take a new snapshot.");
    return found;
  };

  // Where to click an element, in the coordinates of the tab. The click itself is sent by the debugger, as a user's would be.
  const point = () => {
    const target = element();
    if (target.disabled) throw new Error("The element is disabled.");
    target.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
    const at = target.getClientRects()[0];
    if (!at) throw new Error("The element is not on screen.");
    let x = at.x + at.width / 2;
    let y = at.y + at.height / 2;
    // Whatever lies on top at that point receives the click, so the assistant is told when it is not the element.
    const hit = target.getRootNode().elementFromPoint(x, y);
    const covered = hit && !target.contains(hit) && !hit.contains(target) && hit.closest("label")?.control !== target;
    // Coordinates inside a frame are relative to it, so the frames around it are added.
    for (let frame = target.ownerDocument.defaultView.frameElement; frame; frame = frame.ownerDocument.defaultView.frameElement) {
      const around = frame.getBoundingClientRect();
      x += around.x + frame.clientLeft;
      y += around.y + frame.clientTop;
    }
    return { x, y, name: nameOf(target), covered: covered ? nameOf(hit) || hit.tagName.toLowerCase() : "" };
  };

  // Readies a field for typing: what can take inserted text is focused with its content selected, so that the text the debugger
  // inserts replaces it. Choices and pickers are set here, and `done` says that nothing is left to insert.
  const focus = () => {
    const target = element();
    const text = String(request.text);
    if (target.disabled || target.readOnly) throw new Error("The element cannot be edited.");
    target.scrollIntoView({ block: "center", behavior: "instant" });
    target.focus();
    if (target.tagName === "SELECT") {
      const option = [...target.options].find((one) => one.value === text || clean(one.text) === clean(text));
      if (!option) throw new Error(`No such option. There are: ${[...target.options].map((one) => clean(one.text)).join(", ")}`);
      target.value = option.value;
    } else if (["date", "time", "datetime-local", "month", "week", "color", "range"].includes(target.type)) {
      // Frameworks watch the element's own setter, so it is called instead of assigning.
      Object.getOwnPropertyDescriptor(Object.getPrototypeOf(target), "value").set.call(target, text);
    } else if ("select" in target && "value" in target) {
      target.select();
      return { done: false };
    } else if (target.isContentEditable) {
      target.ownerDocument.getSelection().selectAllChildren(target);
      return { done: false };
    } else {
      throw new Error("The element takes no text.");
    }
    target.dispatchEvent(new Event("input", { bubbles: true }));
    target.dispatchEvent(new Event("change", { bubbles: true }));
    return { done: true };
  };

  const scroll = () => {
    if (request.ref) {
      element().scrollIntoView({ block: "center", behavior: "instant" });
      return "Scrolled to the element.";
    }
    const page = window.innerHeight * 0.8;
    const to = { top: -1e9, bottom: 1e9, up: -page, down: page }[request.direction || "down"];
    window.scrollBy({ top: to, behavior: "instant" });
    return `Scrolled; ${Math.round(window.scrollY)} of ${document.documentElement.scrollHeight} pixels.`;
  };

  // A part of a long text, saying where the rest starts.
  const part = (body) => {
    const from = Math.max(0, request.offset || 0);
    const rest = body.length - from - textLimit;
    const more = rest > 0 ? `\n… ${rest} more characters; read with offset ${from + textLimit}.` : "";
    return `${document.title}\n${location.href}\n\n${body.slice(from, from + textLimit)}${more}`;
  };

  const actions = {
    snapshot,
    point,
    focus,
    scroll,
    // Focuses the element a key is meant for.
    aim: () => {
      element().focus();
      return "";
    },
    read: () => part(document.body?.innerText || ""),
    links: () => {
      const lines = [...document.links].map((link) => `${clean(link.innerText)} -> ${link.href}`);
      return part([...new Set(lines)].join("\n"));
    },
    contains: () => (document.body?.innerText || "").includes(request.text),
  };
  try {
    return { ok: actions[request.action]() };
  } catch (error) {
    return { error: String(error.message || error) };
  }
}
