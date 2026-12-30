// Turns a key's name, with modifiers such as `Meta+a`, into the events the debugger sends.

// The bit of each modifier in the DevTools protocol.
const MODIFIERS = { Alt: 1, Control: 2, Ctrl: 2, Meta: 4, Cmd: 4, Shift: 8 };

// The named keys: their code number and the text they type, if any.
const KEYS = {
  Enter: [13, "\r"],
  Tab: [9],
  Escape: [27],
  Backspace: [8],
  Delete: [46],
  ArrowLeft: [37],
  ArrowUp: [38],
  ArrowRight: [39],
  ArrowDown: [40],
  Home: [36],
  End: [35],
  PageUp: [33],
  PageDown: [34],
  Space: [32, " "],
};

// Editing shortcuts that macOS runs from the menu, not the page, so they are named to the debugger.
const COMMANDS = { a: "selectAll", c: "copy", v: "paste", x: "cut", z: "undo" };

// The key-down and key-up events of `name`.
export function keyEvents(name) {
  const parts = String(name).split("+");
  const last = parts.pop() || "+";
  const modifiers = parts.reduce((bits, part) => {
    if (!MODIFIERS[part]) throw new Error(`Unknown modifier: ${part}`);
    return bits | MODIFIERS[part];
  }, 0);
  let key = last;
  let code = last;
  let number;
  let text;
  if (KEYS[last]) {
    [number, text] = KEYS[last];
    if (last === "Space") key = " ";
  } else if (last.length === 1) {
    number = last.toUpperCase().charCodeAt(0);
    code = /[a-z]/i.test(last) ? `Key${last.toUpperCase()}` : "";
    text = last;
  } else {
    throw new Error(`Unknown key: ${last}`);
  }
  // With Control, Alt or Meta a key is a shortcut and types nothing.
  if (modifiers & 7) text = undefined;
  const command = modifiers & 6 ? COMMANDS[last.toLowerCase()] : undefined;
  const event = { key, code, modifiers, windowsVirtualKeyCode: number };
  return [
    { ...event, type: text ? "keyDown" : "rawKeyDown", text, commands: command ? [command] : [] },
    { ...event, type: "keyUp" },
  ];
}
