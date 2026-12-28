# Appearance and accessibility

Sizing, themes, keyboard use and layouts. Part of the [window layout](../window-layout.md).

**Roundness.** Cards, fields, buttons, chips and dialogs share the roundness of the rail's buttons (`rounded_md`, and the theme's
`radius` and `radius_lg`); only dots, avatars and progress bars are circles.

## Sizing rules

- Pixels appear only for terminal geometry, window size/placement, platform boundaries and named constants (`FONT_SIZE`,
  `LEFT_DOCK_WIDTH`, `CHANGE_ROW_HEIGHT`…). Everything else uses Kit size tokens (`gap_2`, `size_5`, `rounded_md`).
- The Kit sizes icons and dock parts in `rem`, so the theme's `font_size` is **never changed**; gCode's own content sets its text size with `FONT_SIZE`.
- Colors come from `cx.theme()` or the palette in `theme.rs` (`colors(cx)`), never from raw `rgb`/`hsla`.

## Theme and custom colors

`theme.rs` holds six palettes: GitHub (default), Carbon, the product's own (`PaletteChoice::Own`, labelled with the product's name), and
Vercel, Azure DevOps and GitLab,
each with a light and a dark appearance (`theme` and `palette` in the preferences, both on the **Appearance** page of Settings, which
shows the appearance as three small pictures of the window and the palettes as cards with a light and a dark ball; `settings_window/appearance.rs`). Views read them through `colors(cx)` or `cx.theme()`, and status lines
use `components::feedback`. Each palette is one file in `crates/ui/themes/` with `light` and `dark` objects: `colors` names every field
of `Colors` as `#rrggbb` or `#rrggbbaa`, and an optional `syntax` replaces the keyword, function, string and comment colors. The files
are built into the program (`theme/builtin.rs`), so a change needs a rebuild. **Theme: Edit Custom Colors…** changes twelve of them per appearance (`theme_colors` in the preferences,
`#rrggbb`), warns where text or the focus outline loses contrast, and imports or exports the changes as `theme.json`. A malformed file is refused with the
reason; malformed saved entries are ignored.

## Keyboard and screen readers

Kit controls bring their own names, focus and keys. A plain element that takes clicks (a row, a card, a tab of the app's own) uses
`components::KeyboardStop` (`keyboard_row`, or `keyboard_stop` when it has a border): Tab reaches it, Enter and Space click it, it is
announced as a button and shows the theme's focus color (`ring`). Give it an `aria_label` when its own text does not name it.
`contrast_of` in `theme.rs` lists the color pairs every palette must keep readable, the focus outline included;
`crates/ui/tests/theme_contrast.rs` checks all of them.

## Layout and Zen Mode

`workspace/layout.rs`. The terminal panel is placed with the **Layout: …** commands (full area, below the editor or right of the editor). **View: Toggle Zen Mode** (`⌥⌘Z`) draws only the editor and
the terminals. Only what is drawn changes, so open files and shells are untouched. The hidden sidebar and the terminal side are saved
(`sidebar_hidden`, `terminal_dock` in the preferences); Zen Mode is not.

Notifications stack at the top right. A successful approval step shows none: the header's button spins while it runs, and only failures and questions are said.
