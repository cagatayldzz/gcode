// Marks on top of the page: run once it lays a drawing surface with its own small toolbar over the page, run again it takes both
// away. The marks stay in view, so a screenshot keeps them.
(function () {
  const id = "workspace-annotations";
  const shown = document.getElementById(id);
  if (shown) {
    shown.remove();
    return;
  }

  const accent = "#2563eb";
  const root = document.createElement("div");
  root.id = id;
  root.style.cssText = "position:fixed;inset:0;z-index:2147483647;cursor:crosshair;font:13px -apple-system,sans-serif;";
  const canvas = document.createElement("canvas");
  const scale = window.devicePixelRatio || 1;
  canvas.width = window.innerWidth * scale;
  canvas.height = window.innerHeight * scale;
  canvas.style.cssText = "position:absolute;inset:0;width:100%;height:100%;";
  const pen = canvas.getContext("2d");
  pen.scale(scale, scale);

  const bar = document.createElement("div");
  bar.dataset.bar = "";
  bar.style.cssText =
    "position:absolute;top:8px;left:50%;transform:translateX(-50%);display:flex;gap:2px;padding:3px;background:#fff;" +
    "color:#111;border:1px solid #ddd;border-radius:6px;box-shadow:0 6px 20px rgba(0,0,0,.18);cursor:default;";
  let mode = "Draw";
  const marks = [];
  const buttons = ["Select", "Region", "Draw", "Erase"].map((name) => {
    const button = document.createElement("button");
    button.textContent = name;
    button.style.cssText = "border:0;border-radius:5px;padding:4px 10px;background:transparent;color:inherit;font:inherit;";
    button.onclick = () => {
      mode = name;
      outline = null;
      paint();
      light();
    };
    bar.appendChild(button);
    return button;
  });
  const light = () =>
    buttons.forEach((button) => {
      button.style.background = button.textContent === mode ? "rgba(37,99,235,.14)" : "transparent";
    });

  let outline = null;
  let current = null;
  const box = (mark, color) => {
    pen.strokeStyle = color;
    pen.fillStyle = "rgba(37,99,235,.10)";
    pen.lineWidth = 2;
    pen.fillRect(mark.x, mark.y, mark.width, mark.height);
    pen.strokeRect(mark.x, mark.y, mark.width, mark.height);
  };
  const paint = () => {
    pen.clearRect(0, 0, window.innerWidth, window.innerHeight);
    for (const mark of marks) {
      if (mark.points) {
        pen.strokeStyle = accent;
        pen.lineWidth = 3;
        pen.lineJoin = "round";
        pen.beginPath();
        mark.points.forEach((point, at) => (at ? pen.lineTo(point.x, point.y) : pen.moveTo(point.x, point.y)));
        pen.stroke();
      } else {
        box(mark, accent);
      }
    }
    if (outline) box(outline, accent);
  };
  // The element of the page under the pointer, looked up with the drawing surface out of the way.
  const under = (event) => {
    root.style.pointerEvents = "none";
    const element = document.elementFromPoint(event.clientX, event.clientY);
    root.style.pointerEvents = "auto";
    if (!element) return null;
    const rect = element.getBoundingClientRect();
    return { x: rect.left, y: rect.top, width: rect.width, height: rect.height };
  };
  const touches = (mark, x, y) =>
    mark.points
      ? mark.points.some((point) => Math.hypot(point.x - x, point.y - y) < 10)
      : x >= mark.x && x <= mark.x + mark.width && y >= mark.y && y <= mark.y + mark.height;

  canvas.onpointerdown = (event) => {
    const at = { x: event.clientX, y: event.clientY };
    if (mode === "Select") {
      const found = under(event);
      if (found) marks.push(found);
    } else if (mode === "Region") {
      current = { x: at.x, y: at.y, width: 0, height: 0 };
      marks.push(current);
    } else if (mode === "Draw") {
      current = { points: [at] };
      marks.push(current);
    } else {
      const found = marks.findLastIndex((mark) => touches(mark, at.x, at.y));
      if (found >= 0) marks.splice(found, 1);
    }
    paint();
  };
  canvas.onpointermove = (event) => {
    if (current && current.points) {
      current.points.push({ x: event.clientX, y: event.clientY });
    } else if (current) {
      current.width = event.clientX - current.x;
      current.height = event.clientY - current.y;
    } else if (mode === "Select") {
      outline = under(event);
    }
    paint();
  };
  canvas.onpointerup = () => {
    current = null;
  };

  root.append(canvas, bar);
  document.documentElement.appendChild(root);
  light();
})();
