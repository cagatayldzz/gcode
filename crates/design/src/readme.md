# Designs

A design is one JSON file, `designs/<name>.design`, drawn natively by the app. It carries its own pictures and fonts, as
data URLs under the `assets` key at the end of the file. Those lines are very long: do not read or rewrite them.

To add a picture, put the file in `designs/<name>.assets/` and name it in `src`; to add a font, put a `.ttf` or `.otf`
in `designs/<name>.assets/fonts/`. The app takes both into the design when it shows it, and rewrites `src` to
`asset:<name>`. The files can be deleted afterwards. Earlier versions of a design are kept by the app.

```json
{
  "format": 1,
  "title": "Store visuals",
  "pages": [{ "id": "page-1", "name": "Page 1" }],
  "notes": [{ "page": "page-1", "x": 0, "y": -200, "text": "Section title" }],
  "boards": [
    { "id": "hero", "page": "page-1", "title": "Hero", "x": 0, "y": 0, "w": 1179, "h": 2556, "fill": "#161c27", "nodes": [] }
  ]
}
```

## Branches

`designs/<name>.design` is the main version. A branch is `designs/<name>.branches/<branch>.design`, made and merged in the
app. When asked to change a branch, change its file and leave the main one alone. Do not write the `.base` files beside
them. Paths in `src` are relative to the folder of the main version.

## Nodes

Every node has `type`, `x`, `y`, `w`, `h` (relative to its parent), and optionally `rotate` (degrees around its center),
`opacity`, `locked`, `radius`, `fill`, `stroke` (`{ "color", "width" }`) and `shadows` (`[{ "x", "y", "blur", "spread",
"color" }]`). Later nodes are drawn over earlier ones.

- `rect`, `ellipse`.
- `text`: `text` (new lines with `\n`, never wrapped for you), `font`, `size`, `weight`, `italic`, `underline`,
  `align` (`left`, `center`, `right`), `lineHeight` (pixels), `letterSpacing` (pixels), `fill` (the color of the letters).
- `image`: `src` (`asset:<name>`, or a path relative to the design's folder), `fit` (`cover`, `contain`, `fill`), `position` (`top`, `center`).
- `path`: `d` (SVG path data in the node's own coordinates).
- `group`: `children`, and `clip` to cut them at the group's edges.

## Paint

A color (`#rrggbb`, `#rrggbbaa`, `rgba(r,g,b,a)`), a gradient, or a list of them drawn from first to last:

- `{ "linear": { "angle": 180, "stops": [[0, "#161c27"], [1, "#0a0d14"]] } }`, with the angle as in CSS.
- `{ "radial": { "cx": 590, "cy": 1073, "r": 900, "stops": [[0, "rgba(60,200,232,0.3)"], [1, "rgba(60,200,232,0)"]] } }`,
  in pixels of the node.

Keep ids of boards and pages stable. The app shows a change to the file by itself.
