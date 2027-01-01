
// The editor of a design file. The host may define HOST before this script: { home, version }.
(() => {
  "use strict";
  const host = typeof HOST === "undefined" ? null : HOST;
  const OPEN = "<!--design:" + "data-->";
  const CLOSE = "<!--/design:" + "data-->";
  const $ = (id) => document.getElementById(id);

  let canvas;
  let assets;
  let page;
  let camera = { x: 0, y: 0, scale: 0.1 };
  let tool = "select";
  let selected = null; // { board, path }
  let focused = null;
  let fill = false;
  let drag = null;
  let version = host ? host.version : null;
  let handle = null;
  let dirty = false;
  let saving = null;
  let timer = null;
  const past = [];
  const future = [];

  // ---------- Data ----------

  const template = (board) => document.querySelector(`template[data-board="${CSS.escape(board)}"]`);
  const names = () => Object.keys(canvas.boards).filter((name) => canvas.boards[name].page === page);
  const json = () => JSON.stringify(canvas, null, 2).replaceAll("</", "<\\/");

  function data() {
    const boards = Object.keys(canvas.boards)
      .map((name) => `<template data-board="${name}">\n${template(name).innerHTML.trim()}\n</template>`);
    return [`<script type="application/json" id="canvas">\n${json()}\n<\/script>`, ...boards].join("\n");
  }

  // Puts an earlier state of the data back.
  function restore(text) {
    const parsed = new DOMParser().parseFromString(`<body>${text}</body>`, "text/html");
    canvas = JSON.parse(parsed.getElementById("canvas").textContent);
    document.querySelectorAll("template[data-board]").forEach((old) => old.remove());
    for (const made of parsed.querySelectorAll("template[data-board]")) document.body.append(document.importNode(made, true));
    if (!canvas.pages.some((entry) => entry.id === page)) page = canvas.pages[0].id;
  }

  // Every change goes through here: it can be undone, is drawn and is saved.
  function change(apply, boards) {
    past.push(data());
    if (past.length > 100) past.shift();
    future.length = 0;
    apply();
    if (boards) boards.forEach(redraw);
    else draw();
    changed();
  }

  function travel(from, to) {
    if (!from.length) return;
    to.push(data());
    restore(from.pop());
    selected = null;
    draw();
    changed();
  }

  function changed() {
    dirty = true;
    outline();
    buttons();
    clearTimeout(timer);
    // A browser can only write the file after the user chose it once.
    if (host || handle) timer = setTimeout(save, 500);
  }

  async function save() {
    if (saving) await saving;
    if (!dirty) return;
    saving = write().then(
      () => say("Saved"),
      (error) => {
        dirty = true;
        say(error.name === "AbortError" ? "Not saved" : error.message);
      },
    ).finally(() => {
      saving = null;
      buttons();
    });
  }

  async function write() {
    const text = data();
    dirty = false;
    if (host) {
      const answer = await fetch(`${location.pathname}?save&version=${version}`, { method: "POST", body: text });
      if (answer.status === 409) return location.reload();
      if (!answer.ok) throw new Error(await answer.text());
      version = await answer.text();
      return;
    }
    if (!window.showOpenFilePicker) throw new Error("This browser cannot write the file; use Chrome or gCode.");
    if (!handle) [handle] = await window.showOpenFilePicker({ types: [{ accept: { "text/html": [".html"] } }] });
    const file = await (await handle.getFile()).text();
    const from = file.indexOf(OPEN);
    const to = file.indexOf(CLOSE, from);
    if (from < 0 || to < 0) {
      handle = null;
      throw new Error("That is not a design file.");
    }
    const writer = await handle.createWritable();
    await writer.write(`${file.slice(0, from + OPEN.length)}\n${text}\n${file.slice(to)}`);
    await writer.close();
  }

  // ---------- Drawing ----------

  function el(tag, properties = {}, ...children) {
    const made = document.createElement(tag);
    Object.assign(made, properties);
    made.append(...children);
    return made;
  }

  function button(label, title, action, properties = {}) {
    const made = el("button", { type: "button", textContent: label, title, ...properties });
    made.setAttribute("aria-label", title);
    made.addEventListener("click", action);
    return made;
  }

  function content(name) {
    assets ??= JSON.parse($("assets").textContent);
    const board = canvas.boards[name];
    const made = el("div", { className: "content" });
    made.style.width = `${board.w}px`;
    made.style.height = `${board.h}px`;
    made.append(template(name).content.cloneNode(true));
    for (const picture of made.querySelectorAll('img[src^="asset:"]')) picture.src = assets[picture.getAttribute("src").slice(6)] || "";
    for (const picture of made.querySelectorAll("img")) picture.draggable = false;
    return made;
  }

  const boardElement = (name) => $("world").querySelector(`.board[data-name="${CSS.escape(name)}"]`);

  function redraw(name) {
    const old = boardElement(name);
    if (!old || !canvas.boards[name]) return draw();
    old.querySelector(".content").replaceWith(content(name));
  }

  function draw() {
    const world = $("world");
    world.replaceChildren();
    for (const note of canvas.notes.filter((note) => note.page === page)) {
      const made = el("div", { className: "note", textContent: note.text });
      made.style.left = `${note.x}px`;
      made.style.top = `${note.y}px`;
      made.addEventListener("dblclick", () => editText(made, () => change(() => { note.text = made.textContent; })));
      world.append(made);
    }
    for (const name of names()) {
      const board = canvas.boards[name];
      const made = el("div", { className: "board" });
      made.dataset.name = name;
      made.style.left = `${board.x}px`;
      made.style.top = `${board.y}px`;
      made.style.setProperty("--width", `${board.w}px`);
      const caption = el("div", { className: "caption" },
        el("span", { textContent: board.title }),
        button("⤢", "Open full window", () => openFocus(name)),
        button("⤓", "Download PNG", () => download([name])));
      made.append(caption, content(name));
      world.append(made);
    }
    $("blank").hidden = names().length > 0;
    drawPages();
    outline();
  }

  function place() {
    $("world").style.transform = `translate(${camera.x}px, ${camera.y}px) scale(${camera.scale})`;
    $("world").style.setProperty("--unscale", 1 / camera.scale);
    $("world").classList.toggle("tiny", camera.scale < 0.06);
    $("percent").textContent = `${Math.round(camera.scale * 100)}%`;
    outline();
  }

  function fit() {
    const boards = names().map((name) => canvas.boards[name]);
    const view = $("view");
    if (!boards.length) {
      camera = { x: 60, y: 80, scale: 0.2 };
      return place();
    }
    const left = Math.min(...boards.map((board) => board.x));
    const top = Math.min(...boards.map((board) => board.y));
    const width = Math.max(...boards.map((board) => board.x + board.w)) - left;
    const height = Math.max(...boards.map((board) => board.y + board.h)) - top;
    const scale = Math.max(Math.min((view.clientWidth - 60) / width, (view.clientHeight - 150) / height, 1), 0.02);
    camera = { scale, x: (view.clientWidth - width * scale) / 2 - left * scale, y: 60 - top * scale };
    place();
  }

  function zoom(factor, x = $("view").clientWidth / 2, y = $("view").clientHeight / 2) {
    const scale = Math.min(Math.max(camera.scale * factor, 0.02), 4);
    camera = { scale, x: x - ((x - camera.x) / camera.scale) * scale, y: y - ((y - camera.y) / camera.scale) * scale };
    place();
  }

  function say(text) {
    $("status").textContent = text;
  }

  // ---------- Pages ----------

  function showMenu(shown) {
    $("menu").hidden = !shown;
    $("pages").setAttribute("aria-expanded", String(shown));
  }

  function drawPages() {
    $("count").textContent = canvas.pages.length;
    $("name").textContent = canvas.pages.find((entry) => entry.id === page).name;
    const entries = canvas.pages.map((entry) => button("", entry.name, () => {
      showMenu(false);
      choose(entry.id);
    }));
    entries.forEach((made, at) => made.append(el("span", { textContent: canvas.pages[at].name }),
      el("span", { textContent: canvas.pages[at].id === page ? "✓" : "" })));
    $("menu").replaceChildren(...entries, el("hr"), button("New page", "New page", addPage));
  }

  function choose(id) {
    page = id;
    sessionStorage.setItem("page", id);
    selected = null;
    draw();
    fit();
  }

  function addPage() {
    showMenu(false);
    let number = canvas.pages.length + 1;
    while (canvas.pages.some((entry) => entry.id === `page-${number}`)) number += 1;
    change(() => canvas.pages.push({ id: `page-${number}`, name: `Page ${number}` }));
    choose(`page-${number}`);
  }

  // ---------- Selection ----------

  const pathOf = (node, root) => {
    const path = [];
    for (; node && node !== root; node = node.parentElement) path.unshift([...node.parentElement.children].indexOf(node));
    return path;
  };
  const walk = (root, path) => path.reduce((node, at) => node?.children[at], root);
  const source = (target = selected) => walk(template(target.board).content, target.path);
  const shown = (target = selected) => {
    const board = boardElement(target.board);
    return board && walk(board.querySelector(".content"), target.path);
  };
  const isBoard = (target = selected) => target && target.path.length <= 1;

  function select(target) {
    selected = target;
    outline(true);
  }

  // What a press on a board means: the deepest element under it that is not locked.
  function targetOf(node) {
    const board = node.closest(".board");
    if (!board) return null;
    const root = board.querySelector(".content");
    if (!root.contains(node) || node === root) return { board: board.dataset.name, path: [0] };
    if (node.ownerSVGElement) node = node.closest("svg");
    while (node !== root && node.closest("[data-locked]")) node = node.closest("[data-locked]").parentElement;
    return { board: board.dataset.name, path: node === root ? [0] : pathOf(node, root) };
  }

  let formatted = "";

  // Lays the blue frame and the format bar over what is selected.
  function outline(rebuild) {
    const node = selected && canvas.boards[selected.board]?.page === page ? shown() : null;
    $("selection").hidden = !node || !!focused;
    $("format").hidden = !node || !!focused;
    if (!node) {
      formatted = "";
      return;
    }
    const at = node.getBoundingClientRect();
    Object.assign($("selection").style, { left: `${at.left - 1}px`, top: `${at.top - 1}px`, width: `${at.width + 2}px`, height: `${at.height + 2}px` });
    const key = `${selected.board}:${selected.path}`;
    if (rebuild || key !== formatted) {
      formatted = key;
      drawFormat(node);
    }
    const bar = $("format");
    const width = bar.offsetWidth;
    bar.style.left = `${Math.min(Math.max(at.left + at.width / 2 - width / 2, 8), innerWidth - width - 8)}px`;
    bar.style.top = `${Math.min(Math.max(at.top - 52, 52), innerHeight - 110)}px`;
  }

  const hex = (color) => {
    const parts = color.match(/[\d.]+/g);
    return parts ? `#${parts.slice(0, 3).map((part) => Math.round(Number(part)).toString(16).padStart(2, "0")).join("")}` : "#000000";
  };

  // Changes the style of the selected element, in the file and on screen.
  function style(apply) {
    const target = { ...selected };
    change(() => apply(source(target).style), [target.board]);
    outline(true);
  }

  function input(type, value, title, action) {
    const made = el("input", { type, value, title });
    made.setAttribute("aria-label", title);
    made.addEventListener("change", () => action(made.value));
    return made;
  }

  function drawFormat(node) {
    const computed = getComputedStyle(node);
    const items = [];
    if (isBoard()) {
      const name = selected.board;
      const board = canvas.boards[name];
      const size = (side, label) => input("number", board[side], label, (value) => {
        if (!(Number(value) > 0)) return;
        change(() => {
          board[side] = Number(value);
          source({ board: name, path: [0] }).style[side === "w" ? "width" : "height"] = `${value}px`;
        });
      });
      items.push(
        input("text", board.title, "Board name", (value) => change(() => { board.title = value; })),
        size("w", "Width"), size("h", "Height"),
        input("color", hex(computed.backgroundColor), "Fill", (value) => style((css) => { css.background = value; })),
        button("⧉", "Duplicate board", duplicate),
        button("⚿", "Unlock everything", () => change(() => template(name).content.querySelectorAll("[data-locked]")
          .forEach((locked) => locked.removeAttribute("data-locked")), [name])),
      );
    } else {
      const text = node.textContent.trim().length > 0;
      if (text) {
        const toggle = (label, title, on, apply) => {
          const made = button(label, title, () => style(apply));
          made.setAttribute("aria-pressed", String(on));
          return made;
        };
        const bold = Number(computed.fontWeight) >= 600;
        const italic = computed.fontStyle === "italic";
        const underline = computed.textDecorationLine.includes("underline");
        const clipped = computed.webkitTextFillColor.endsWith(", 0)");
        items.push(
          input("number", Math.round(parseFloat(computed.fontSize)), "Text size", (value) => style((css) => { css.fontSize = `${value}px`; })),
          toggle("B", "Bold", bold, (css) => { css.fontWeight = bold ? "400" : "800"; }),
          toggle("I", "Italic", italic, (css) => { css.fontStyle = italic ? "normal" : "italic"; }),
          toggle("U", "Underline", underline, (css) => { css.textDecoration = underline ? "none" : "underline"; }),
          input("color", hex(computed.color), "Text color", (value) => style((css) => {
            // Text painted by a gradient takes a plain color only once the gradient is gone.
            if (clipped) css.background = "none";
            css.color = value;
            css.webkitTextFillColor = value;
          })),
          button("☰", "Align: left, center, right", () => style((css) => {
            css.textAlign = { left: "center", start: "center", center: "right" }[computed.textAlign] || "left";
          })),
        );
      }
      items.push(
        input("color", hex(computed.backgroundColor), "Fill", (value) => style((css) => { css.background = value; })),
        input("number", Math.round(parseFloat(computed.borderTopLeftRadius)) || 0, "Corner radius", (value) => style((css) => { css.borderRadius = `${value}px`; })),
        button("↑", "Bring to front", () => reorder(true)),
        button("↓", "Send to back", () => reorder(false)),
        button("⧉", "Duplicate (⌘D)", duplicate),
        button("🔒", "Lock", () => {
          const target = selected;
          change(() => source(target).setAttribute("data-locked", ""), [target.board]);
          select(null);
        }),
      );
    }
    items.push(
      button("💬", "Ask for a change", () => showAsk(true)),
      button("🗑", "Delete (⌫)", remove),
    );
    $("format").replaceChildren(...items);
  }

  function reorder(front) {
    const target = selected;
    let moved;
    change(() => {
      const node = source(target);
      const parent = node.parentElement;
      if (front) parent.append(node);
      else parent.prepend(node);
      moved = [...parent.children].indexOf(node);
    }, [target.board]);
    select({ board: target.board, path: [...target.path.slice(0, -1), moved] });
  }

  function freeId(base) {
    let number = 2;
    while (canvas.boards[`${base}-${number}`]) number += 1;
    return `${base}-${number}`;
  }

  // Where another board goes: to the right of the row it belongs to.
  function besideRow(y) {
    const row = names().map((name) => canvas.boards[name]).filter((board) => Math.abs(board.y - y) < 200);
    return row.length ? Math.max(...row.map((board) => board.x + board.w)) + 120 : 0;
  }

  function addBoard(id, board, markup) {
    canvas.boards[id] = board;
    const made = el("template");
    made.setAttribute("data-board", id);
    made.innerHTML = markup;
    document.body.append(made);
  }

  function duplicate() {
    if (!selected) return;
    const target = selected;
    if (isBoard(target)) {
      const board = canvas.boards[target.board];
      const id = freeId(target.board);
      change(() => addBoard(id, { ...board, x: besideRow(board.y), title: `${board.title} copy` }, template(target.board).innerHTML));
      return select({ board: id, path: [0] });
    }
    change(() => {
      const node = source(target);
      const copy = node.cloneNode(true);
      const [x, y] = offset(node);
      copy.style.translate = `${x + 24}px ${y + 24}px`;
      node.after(copy);
    }, [target.board]);
    select({ board: target.board, path: [...target.path.slice(0, -1), target.path.at(-1) + 1] });
  }

  function remove() {
    if (!selected) return;
    const target = selected;
    selected = null;
    if (isBoard(target)) {
      return change(() => {
        delete canvas.boards[target.board];
        template(target.board).remove();
      });
    }
    change(() => source(target).remove(), [target.board]);
  }

  const offset = (node) => {
    const [x = 0, y = 0] = (node.style.translate || "").split(" ").map(parseFloat);
    return [x || 0, y || 0];
  };

  // ---------- Text ----------

  function editText(node, done) {
    if (node.isContentEditable) return;
    const before = node.innerHTML;
    node.contentEditable = "true";
    node.focus();
    getSelection().selectAllChildren(node);
    node.addEventListener("keydown", (event) => {
      event.stopPropagation();
      if (event.key === "Escape") {
        node.innerHTML = before;
        node.blur();
      }
    });
    node.addEventListener("blur", () => {
      node.removeAttribute("contenteditable");
      if (node.innerHTML !== before) done();
    }, { once: true });
  }

  function editSelected() {
    const target = selected;
    const node = shown(target);
    // An element with pictures is left alone: its markup on screen holds their data.
    if (!node || isBoard(target) || node.querySelector("img, svg")) return;
    editText(node, () => {
      const markup = node.innerHTML;
      change(() => { source(target).innerHTML = markup; }, [target.board]);
    });
  }

  // ---------- Adding ----------

  function setTool(name) {
    tool = name;
    $("view").dataset.tool = name;
    for (const made of $("tools").querySelectorAll("[data-tool]")) made.setAttribute("aria-pressed", String(made.dataset.tool === name));
  }

  // Appends an element to a board and selects it.
  function add(board, node) {
    change(() => source({ board, path: [0] }).append(node), [board]);
    select({ board, path: [0, source({ board, path: [0] }).children.length - 1] });
  }

  function box(tag, css) {
    const made = el(tag);
    made.style.cssText = `position:absolute;${css}`;
    return made;
  }

  function addFrame() {
    const like = selected ? canvas.boards[selected.board] : canvas.boards[names()[0]];
    const w = like?.w ?? 1179;
    const h = like?.h ?? 2556;
    const y = like?.y ?? 0;
    const id = freeId("board");
    change(() => addBoard(id, { x: besideRow(y), y, w, h, title: `Board ${w}×${h}`, page },
      `<div style="position:relative;width:${w}px;height:${h}px;overflow:hidden;background:#161c27;font-family:Inter,sans-serif"></div>`));
    setTool("select");
    select({ board: id, path: [0] });
  }

  function finishShape(state) {
    const { board, from, to, points } = state;
    const width = canvas.boards[board].w;
    const unit = width / 1000;
    let node;
    if (state.tool === "pencil") {
      if (points.length < 2) return;
      const pad = 8 * unit;
      const left = Math.min(...points.map((p) => p[0])) - pad;
      const top = Math.min(...points.map((p) => p[1])) - pad;
      const w = Math.max(...points.map((p) => p[0])) - left + pad;
      const h = Math.max(...points.map((p) => p[1])) - top + pad;
      node = document.createElementNS("http://www.w3.org/2000/svg", "svg");
      node.setAttribute("viewBox", `0 0 ${Math.round(w)} ${Math.round(h)}`);
      node.setAttribute("preserveAspectRatio", "none");
      node.style.cssText = `position:absolute;left:${left}px;top:${top}px;width:${w}px;height:${h}px;overflow:visible`;
      const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
      path.setAttribute("d", `M${points.map((p) => `${Math.round(p[0] - left)} ${Math.round(p[1] - top)}`).join("L")}`);
      Object.entries({ fill: "none", stroke: "#3cc8e8", "stroke-width": Math.max(6 * unit, 2), "stroke-linecap": "round", "stroke-linejoin": "round" })
        .forEach(([name, value]) => path.setAttribute(name, value));
      node.append(path);
    } else {
      const left = Math.min(from[0], to[0]);
      const top = Math.min(from[1], to[1]);
      let w = Math.abs(to[0] - from[0]);
      let h = Math.abs(to[1] - from[1]);
      if (w < 5 * unit && h < 5 * unit) [w, h] = [240 * unit, 240 * unit];
      node = box("div", `left:${left}px;top:${top}px;width:${w}px;height:${h}px;background:#3cc8e8;border-radius:${state.tool === "ellipse" ? "50%" : `${16 * unit}px`}`);
    }
    add(board, node);
    setTool("select");
  }

  function pointOn(board, event) {
    const at = boardElement(board).getBoundingClientRect();
    return [(event.clientX - at.left) / camera.scale, (event.clientY - at.top) / camera.scale];
  }

  // ---------- Pointer ----------

  function press(event) {
    let pressed = event.target;
    const active = document.activeElement;
    // A press on the canvas takes no focus by itself, so what is being typed in is finished here first.
    if (active && active !== document.body && !active.contains(pressed)) {
      active.blur();
      if (!pressed.isConnected) pressed = document.elementFromPoint(event.clientX, event.clientY);
    }
    if (!pressed || event.button > 1 || pressed.closest("button, [contenteditable]")) return;
    const at = { x: event.clientX, y: event.clientY };
    const corner = pressed.dataset?.corner;
    if (corner) {
      const node = shown();
      const [tx, ty] = offset(node);
      drag = { kind: "resize", corner, at, node, w: node.offsetWidth || node.getBoundingClientRect().width / camera.scale,
        h: node.offsetHeight || node.getBoundingClientRect().height / camera.scale, tx, ty, target: selected };
      return event.preventDefault();
    }
    if (tool === "hand" || event.button === 1 || pressed === $("view")) {
      if (tool === "select") select(null);
      drag = { kind: "pan", at };
      return;
    }
    const board = pressed.closest(".board");
    if (!board) return;
    const name = board.dataset.name;
    if (pressed.closest(".caption")) {
      select({ board: name, path: [0] });
      drag = { kind: "board", at, name, x: canvas.boards[name].x, y: canvas.boards[name].y };
      return;
    }
    const point = pointOn(name, event);
    if (tool === "text" || tool === "sticky") {
      const unit = canvas.boards[name].w / 1000;
      const node = tool === "text"
        ? box("div", `left:${point[0]}px;top:${point[1]}px;font-family:Inter,sans-serif;font-weight:800;font-size:${64 * unit}px;color:#ffffff;white-space:pre-wrap`)
        : box("div", `left:${point[0]}px;top:${point[1]}px;width:${300 * unit}px;min-height:${300 * unit}px;padding:${24 * unit}px;background:#ffe27a;color:#222;font-size:${36 * unit}px;border-radius:${12 * unit}px`);
      node.textContent = tool === "text" ? "Text" : "Note";
      add(name, node);
      setTool("select");
      event.preventDefault();
      return editSelected();
    }
    if (tool !== "select") {
      drag = { kind: "shape", tool, board: name, from: point, to: point, points: [point] };
      return event.preventDefault();
    }
    const target = targetOf(pressed);
    // A press inside what is selected moves it, so that a parent chosen with Escape can be dragged by its children.
    const held = selected && selected.board === target.board && !isBoard() && shown()?.contains(pressed);
    if (!held) select(target);
    if (!isBoard()) {
      const node = shown();
      const [tx, ty] = offset(node);
      drag = { kind: "move", at, node, tx, ty, target: selected };
    } else {
      drag = { kind: "pan", at };
    }
    event.preventDefault();
  }

  function move(event) {
    if (!drag || !event.buttons) return;
    const dx = event.clientX - (drag.at?.x ?? 0);
    const dy = event.clientY - (drag.at?.y ?? 0);
    const bx = dx / camera.scale;
    const by = dy / camera.scale;
    if (drag.kind === "pan") {
      camera.x += dx;
      camera.y += dy;
      drag.at = { x: event.clientX, y: event.clientY };
      return place();
    }
    if (drag.kind === "shape") {
      drag.to = pointOn(drag.board, event);
      drag.points.push(drag.to);
      return;
    }
    if (!drag.moved && Math.hypot(dx, dy) < 4) return;
    drag.moved = true;
    if (drag.kind === "board") {
      drag.to = { x: Math.round(drag.x + bx), y: Math.round(drag.y + by) };
      Object.assign(boardElement(drag.name).style, { left: `${drag.to.x}px`, top: `${drag.to.y}px` });
    } else if (drag.kind === "move") {
      drag.node.style.translate = `${Math.round(drag.tx + bx)}px ${Math.round(drag.ty + by)}px`;
    } else {
      const west = drag.corner.includes("w");
      const north = drag.corner.includes("n");
      const width = Math.max(Math.round(drag.w + (west ? -bx : bx)), 4);
      const height = Math.max(Math.round(drag.h + (north ? -by : by)), 4);
      Object.assign(drag.node.style, { width: `${width}px`, height: `${height}px`, boxSizing: "border-box",
        translate: `${Math.round(drag.tx + (west ? drag.w - width : 0))}px ${Math.round(drag.ty + (north ? drag.h - height : 0))}px` });
    }
    outline();
  }

  function release() {
    const state = drag;
    drag = null;
    if (!state) return;
    if (state.kind === "shape") return finishShape(state);
    if (!state.moved) return;
    if (state.kind === "board") return change(() => Object.assign(canvas.boards[state.name], state.to));
    if (state.kind === "resize" && isBoard(state.target)) return redraw(state.target.board);
    const css = state.node.style.cssText;
    change(() => { source(state.target).style.cssText = css; }, [state.target.board]);
    outline(true);
  }

  // ---------- Full window ----------

  function openFocus(name) {
    focused = name;
    $("focus").hidden = false;
    $("which").replaceChildren(...names().map((each) => el("option", { value: each, textContent: canvas.boards[each].title })));
    $("which").value = name;
    const board = canvas.boards[name];
    const stage = $("stage");
    const across = (stage.clientWidth - 40) / board.w;
    const down = (stage.clientHeight - 40) / board.h;
    const scale = fill ? Math.max(across, down) : Math.min(across, down);
    const made = content(name);
    made.style.transform = `scale(${scale})`;
    const holder = el("div", {}, made);
    Object.assign(holder.style, { width: `${board.w * scale}px`, height: `${board.h * scale}px` });
    stage.replaceChildren(holder);
    $("fill").setAttribute("aria-pressed", String(fill));
    $("fit").setAttribute("aria-pressed", String(!fill));
    outline();
  }

  function closeFocus() {
    focused = null;
    $("focus").hidden = true;
    outline();
  }

  function step(by) {
    const list = names();
    openFocus(list[(list.indexOf(focused) + by + list.length) % list.length]);
  }

  // ---------- Asking an assistant ----------

  function showAsk(visible) {
    $("ask").hidden = !visible;
    if (visible) $("wish").focus();
  }

  // The request with what an assistant needs to find the thing it is about.
  function request(wish) {
    const lines = [`In the design file \`${decodeURIComponent(location.pathname)}\``];
    const board = focused ?? selected?.board;
    const name = canvas.pages.find((entry) => entry.id === page).name;
    lines[0] += board ? `, board \`${board}\` ("${canvas.boards[board].title}", page ${name}):` : `, page ${name}:`;
    if (!focused && selected && !isBoard()) {
      const markup = source().outerHTML.replace(/\s+/g, " ");
      lines.push(`Selected element: \`${markup.length > 300 ? `${markup.slice(0, 300)}…` : markup}\``);
    }
    lines.push(wish, "The comment at the top of the file explains its format; do not read the long font and asset lines.");
    return lines.join("\n");
  }

  async function ask() {
    const wish = $("wish").value.trim();
    if (!wish) return;
    await save();
    try {
      if (host) {
        const answer = await fetch(`${location.pathname}?ask`, { method: "POST", body: request(wish) });
        if (!answer.ok) throw new Error(await answer.text());
        say("Added to the message: choose the agent and send it");
      } else {
        await navigator.clipboard.writeText(request(wish));
        say("Copied: paste it to your assistant");
      }
      $("wish").value = "";
      showAsk(false);
    } catch (error) {
      say(error.message);
    }
  }

  // ---------- Download ----------

  // A PNG without a transparency channel, which the stores refuse in a screenshot.
  async function opaquePng(pixels, w, h) {
    const rows = new Uint8Array((w * 3 + 1) * h);
    for (let y = 0, at = 0, from = 0; y < h; y += 1) {
      at += 1;
      for (let x = 0; x < w; x += 1, from += 4) {
        rows[at++] = pixels[from];
        rows[at++] = pixels[from + 1];
        rows[at++] = pixels[from + 2];
      }
    }
    const packed = new Uint8Array(await new Response(new Blob([rows]).stream().pipeThrough(new CompressionStream("deflate"))).arrayBuffer());
    const table = Array.from({ length: 256 }, (_, n) => {
      for (let bit = 0; bit < 8; bit += 1) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1;
      return n >>> 0;
    });
    const chunk = (type, body) => {
      const made = new Uint8Array(body.length + 12);
      const numbers = new DataView(made.buffer);
      numbers.setUint32(0, body.length);
      made.set([...type].map((letter) => letter.charCodeAt(0)), 4);
      made.set(body, 8);
      let sum = 0xffffffff;
      for (let at = 4; at < body.length + 8; at += 1) sum = table[(sum ^ made[at]) & 255] ^ (sum >>> 8);
      numbers.setUint32(body.length + 8, (sum ^ 0xffffffff) >>> 0);
      return made;
    };
    const header = new Uint8Array(13);
    new DataView(header.buffer).setUint32(0, w);
    new DataView(header.buffer).setUint32(4, h);
    header.set([8, 2, 0, 0, 0], 8);
    const file = new Blob([new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", header), chunk("IDAT", packed), chunk("IEND", new Uint8Array(0))]);
    return new Promise((done) => {
      const reader = new FileReader();
      reader.onload = () => done(reader.result.replace(/^data:[^;]*;/, "data:image/png;"));
      reader.readAsDataURL(file);
    });
  }

  // A board drawn into a picture of its own size: its markup inside an SVG, which the browser draws on a canvas.
  async function picture(name) {
    const { w, h } = canvas.boards[name];
    const styles = `<style>${$("fonts").textContent} .content{overflow:hidden;font-family:'Inter',system-ui,sans-serif;font-size:16px;line-height:normal;color:#000}</style>`;
    const markup = new XMLSerializer().serializeToString(content(name));
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><foreignObject width="100%" height="100%">` +
      `<div xmlns="http://www.w3.org/1999/xhtml">${styles}${markup}</div></foreignObject></svg>`;
    const image = new Image();
    image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
    await image.decode();
    // The web view decodes the pictures inside the SVG a moment after the SVG itself.
    await new Promise((done) => setTimeout(done, 300));
    const target = el("canvas", { width: w, height: h });
    const drawing = target.getContext("2d", { alpha: false });
    drawing.drawImage(image, 0, 0);
    return opaquePng(drawing.getImageData(0, 0, w, h).data, w, h);
  }

  async function download(list) {
    for (const name of list) {
      say(`Saving ${name}.png`);
      try {
        el("a", { href: await picture(name), download: `${name}.png` }).click();
      } catch (error) {
        return say(`${name}: ${error.message}`);
      }
    }
    say("Saved to Downloads");
  }

  // ---------- The window ----------

  function buttons() {
    $("undo").disabled = !past.length;
    $("redo").disabled = !future.length;
    $("save").hidden = !!(host || handle) || !dirty;
  }

  function build() {
    const ui = el("div", { className: "ui" });
    const bar = el("header", { className: "bar" },
      ...(host ? [button("⌂", "All designs", () => { location.href = host.home; })] : []),
      button("", "Pages", () => showMenu($("menu").hidden), { id: "pages" }),
      el("span", { className: "grow", id: "status" }),
      button("Save", "Choose this file to save into", save, { id: "save" }),
      button("−", "Zoom out", () => zoom(0.8)),
      button("", "Fit (0)", fit, { id: "percent" }),
      button("+", "Zoom in", () => zoom(1.25)),
      button("⤓ All", "Download every board of the page", () => download(names())));
    const view = el("main", { id: "view" }, el("div", { id: "world" }), el("div", { id: "blank", textContent: "This page is empty: add a frame, or ask for one." }));
    const tools = [["select", "➤", "Select (V)"], ["hand", "✋", "Hand (H)"], ["text", "T", "Text (T)"], ["rect", "▭", "Rectangle (R)"],
      ["ellipse", "◯", "Ellipse (O)"], ["sticky", "🗒", "Sticky note (N)"], ["pencil", "✎", "Draw (P)"]].map(([name, label, title]) => {
      const made = button(label, title, () => setTool(name));
      made.dataset.tool = name;
      return made;
    });
    ui.append(bar, el("div", { className: "panel", id: "menu", hidden: true }));
    const wish = el("input", { id: "wish", placeholder: "Describe a change" });
    wish.addEventListener("keydown", (event) => {
      event.stopPropagation();
      if (event.key === "Enter") ask();
      if (event.key === "Escape") showAsk(false);
    });
    const focus = el("div", { id: "focus", hidden: true },
      el("header", { className: "bar" },
        button("←", "Back (Esc)", closeFocus),
        el("select", { id: "which", title: "Board" }),
        el("span", { className: "grow" }),
        button("Fill", "Fill the window", () => { fill = true; openFocus(focused); }, { id: "fill" }),
        button("Fit", "Fit the window", () => { fill = false; openFocus(focused); }, { id: "fit" }),
        button("⤓", "Download PNG", () => download([focused])),
        button("💬 Ask", "Ask for a change", () => showAsk($("ask").hidden))),
      el("div", { id: "stage" }));
    ui.append(focus,
      el("div", { id: "selection", hidden: true }, ...["nw", "ne", "sw", "se"].map((corner) => {
        const made = el("i");
        made.dataset.corner = corner;
        return made;
      })),
      el("div", { className: "panel", id: "format", hidden: true }),
      el("div", { className: "panel", id: "ask", hidden: true }, wish, button("↑", "Send", ask)),
      el("nav", { className: "panel", id: "tools" }, ...tools,
        button("#", "New frame (F)", addFrame),
        button("↶", "Undo (⌘Z)", () => travel(past, future), { id: "undo" }),
        button("↷", "Redo (⇧⌘Z)", () => travel(future, past), { id: "redo" }),
        button("💬 Ask", "Ask for a change", () => showAsk($("ask").hidden))));
    document.body.prepend(ui, view);
    // The page button holds the count, the name and the arrow.
    $("pages").append(el("span", { id: "count" }), el("span", { id: "name" }), el("span", { textContent: "⌄" }));
    ui.style.display = "contents";
    ui.firstChild.style.order = "-1";
    $("which").addEventListener("change", (event) => openFocus(event.target.value));
  }

  function listen() {
    const view = $("view");
    view.addEventListener("pointerdown", press);
    $("selection").addEventListener("pointerdown", press);
    addEventListener("pointermove", move);
    addEventListener("pointerup", release);
    addEventListener("pointerdown", (event) => {
      if (!event.target.closest("#menu, #pages")) showMenu(false);
    }, true);
    view.addEventListener("dblclick", (event) => {
      if (tool === "select" && selected && !event.target.closest("button, .note")) editSelected();
    });
    view.addEventListener("wheel", (event) => {
      event.preventDefault();
      const at = view.getBoundingClientRect();
      if (event.ctrlKey || event.metaKey) {
        zoom(Math.exp(-event.deltaY * 0.01), event.clientX - at.left, event.clientY - at.top);
      } else {
        camera.x -= event.deltaX;
        camera.y -= event.deltaY;
        place();
      }
    }, { passive: false });
    let pinched = 1;
    view.addEventListener("gesturestart", (event) => {
      event.preventDefault();
      pinched = 1;
    });
    view.addEventListener("gesturechange", (event) => {
      event.preventDefault();
      const at = view.getBoundingClientRect();
      zoom(event.scale / pinched, event.clientX - at.left, event.clientY - at.top);
      pinched = event.scale;
    });
    addEventListener("resize", () => (focused ? openFocus(focused) : outline()));
    addEventListener("beforeunload", (event) => {
      if (dirty && !host) event.preventDefault();
    });
    addEventListener("keydown", keys);
  }

  function keys(event) {
    if (event.target.closest("input, select, [contenteditable]")) return;
    const command = event.metaKey || event.ctrlKey;
    const key = event.key.toLowerCase();
    if (command && key === "z") {
      event.preventDefault();
      return event.shiftKey ? travel(future, past) : travel(past, future);
    }
    if (command && key === "s") {
      event.preventDefault();
      return save();
    }
    if (command && key === "d") {
      event.preventDefault();
      return duplicate();
    }
    if (command) return;
    if (focused) {
      if (key === "escape") closeFocus();
      if (key === "arrowleft") step(-1);
      if (key === "arrowright") step(1);
      return;
    }
    const chosen = { v: "select", h: "hand", t: "text", r: "rect", o: "ellipse", n: "sticky", p: "pencil" }[key];
    if (chosen) setTool(chosen);
    else if (key === "f") addFrame();
    else if (key === "0") fit();
    else if (key === "+" || key === "=") zoom(1.25);
    else if (key === "-") zoom(0.8);
    else if (key === "backspace" || key === "delete") remove();
    else if (key === "enter" && selected) editSelected();
    else if (key === "escape") {
      showMenu(false);
      // Each press goes one element up, then lets go.
      if (selected && !isBoard() && selected.path.length > 2) select({ board: selected.board, path: selected.path.slice(0, -1) });
      else select(null);
    } else if (key.startsWith("arrow") && selected && !isBoard()) {
      event.preventDefault();
      const by = event.shiftKey ? 10 : 1;
      const [dx, dy] = { arrowleft: [-by, 0], arrowright: [by, 0], arrowup: [0, -by], arrowdown: [0, by] }[key];
      style((css) => {
        const [x = 0, y = 0] = (css.translate || "").split(" ").map(parseFloat);
        css.translate = `${(x || 0) + dx}px ${(y || 0) + dy}px`;
      });
    }
  }

  // Inside a host the page loads itself again when someone else wrote the file.
  function watch() {
    setInterval(async () => {
      if (saving || dirty || document.querySelector("[contenteditable]")) return;
      const now = await (await fetch(`${location.pathname}?version`)).text();
      if (!saving && !dirty && now !== String(version)) location.reload();
    }, 1500);
  }

  addEventListener("DOMContentLoaded", () => {
    canvas = JSON.parse($("canvas").textContent);
    build();
    listen();
    const last = sessionStorage.getItem("page");
    page = canvas.pages.some((entry) => entry.id === last) ? last : canvas.pages[0].id;
    setTool("select");
    draw();
    fit();
    buttons();
    if (host) watch();
  });

  // For checks and scripts outside the editor.
  window.design = { picture, select, data: () => data() };
})();
