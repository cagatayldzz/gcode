//! The app's light and dark colors and fonts, switched with the system appearance.
//! The palettes follow the GitHub Default editor themes (https://github.com/primer/github-vscode-theme).

use gpui_kit::{
  component::{ActiveTheme as _, Theme, ThemeMode},
  *,
};
use ws_storage::{FontChoice, ThemeChoice, ThemeColors};

/// The size of the text the interface draws itself. The kit's own parts (icons, dock tabs) are sized in `rem`,
/// which stays at the theme's 16 px.
pub(crate) const FONT_SIZE: Pixels = px(14.);

/// Secondary text, such as a changed file's folder.
pub(crate) const FONT_SIZE_SM: Pixels = px(12.);

/// Figures beside a name, such as how far a branch is ahead of and behind another.
pub(crate) const FONT_SIZE_XS: Pixels = px(11.);

/// The colors of one appearance.
#[derive(Clone, Copy)]
pub(crate) struct Colors {
  /// The main area: editor, terminal and the window.
  pub background: Hsla,
  pub text: Hsla,
  pub text_secondary: Hsla,
  /// The sidebar, editor tab strip and dock panels.
  pub surface: Hsla,
  /// A slightly raised surface: the status bar, empty-state icons.
  pub surface_alt: Hsla,
  /// Quick Input and editor widget background.
  pub widget: Hsla,
  /// Secondary button background.
  pub secondary_button: Hsla,
  /// Hovered secondary button background.
  pub secondary_button_hover: Hsla,
  /// Text on secondary buttons.
  pub secondary_button_text: Hsla,
  /// Scrollbar thumb at rest.
  pub scrollbar_thumb: Hsla,
  /// Scrollbar thumb under the pointer.
  pub scrollbar_thumb_hover: Hsla,
  /// Editor text selection color.
  pub editor_selection: Hsla,
  /// Editor whitespace glyphs.
  pub editor_whitespace: Hsla,
  /// The fill on the visible line of a folded region.
  pub editor_fold: Hsla,
  /// Inactive editor gutter line numbers.
  pub editor_line_number: Hsla,
  /// Foreground for entries ignored by Git.
  pub ignored: Hsla,
  /// Editor gutter marker for added lines.
  pub gutter_added: Hsla,
  /// Editor gutter marker for deleted lines.
  pub gutter_deleted: Hsla,
  pub border: Hsla,
  /// The outline of input controls.
  pub control_border: Hsla,
  /// The row that is chosen.
  pub selected: Hsla,
  /// A selected row while the pointer is on it: a little deeper than `selected`, so that the pointer still shows.
  pub selected_hover: Hsla,
  /// The Explorer tree guide for an expanded folder.
  pub explorer_guide: Hsla,
  pub explorer_selected: Hsla,
  pub explorer_selected_text: Hsla,

  /// Orange for the open activity log and running terminal commands.
  pub activity_accent: Hsla,

  pub hover: Hsla,
  /// The window title band.
  pub rail: Hsla,
  pub rail_hover: Hsla,
  /// The hover color of an item on a `rail_hover` background, such as the inside of a category.
  pub rail_item_hover: Hsla,
  pub rail_text: Hsla,
  /// The accent for selection controls and badges.
  pub accent: Hsla,
  pub accent_hover: Hsla,
  /// Text and icons drawn on the accent color.
  pub on_accent: Hsla,
  pub primary_button: Hsla,
  pub primary_button_hover: Hsla,
  pub primary_button_active: Hsla,
  pub link: Hsla,
  pub link_hover: Hsla,
  /// Marks for new, deleted, modified, renamed and conflicted files.
  pub new: Hsla,
  pub deleted: Hsla,
  pub modified: Hsla,
  /// The bar in the editor's gutter beside lines that were changed.
  pub gutter_modified: Hsla,
  pub renamed: Hsla,
  pub conflicted: Hsla,
  /// The whole-line backgrounds of added and removed lines in a diff.
  pub diff_added: Hsla,
  pub diff_removed: Hsla,
  /// The line-number backgrounds and the stronger highlights for changed words.
  pub diff_added_gutter: Hsla,
  pub diff_removed_gutter: Hsla,
  pub diff_added_word: Hsla,
  pub diff_removed_word: Hsla,
  /// The band of folded lines, its expand buttons and its text.
  pub diff_band: Hsla,
  pub diff_band_button: Hsla,
  pub diff_band_text: Hsla,
}

/// The line between the rows of a list: the theme's border, half as strong, so that it separates without drawing the eye. It follows
/// the palette, so it is a light line on the dark theme and a dark one on the light theme.
pub(crate) fn row_divider(palette: &Colors) -> Hsla {
  palette.border.opacity(0.5)
}

/// Convert an RGB palette entry to the color representation used by the theme.
fn hex(value: u32) -> Hsla {
  rgb(value).into()
}

/// The colors a project's avatar can take, as `(name, #rrggbb)`.
pub(crate) const PROJECT_COLORS: [(&str, &str); 8] = [
  ("Blue", "#4d8dff"),
  ("Purple", "#8b7bff"),
  ("Pink", "#f066b0"),
  ("Red", "#ee5a5a"),
  ("Orange", "#f0883e"),
  ("Yellow", "#d9a62e"),
  ("Green", "#3fb68b"),
  ("Teal", "#2fb5c9"),
];

/// Convert a GitHub theme entry with alpha into the app's color representation.
fn hex_alpha(value: u32) -> Hsla {
  rgba(value).into()
}

/// A stored `#rrggbb` color.
pub(crate) fn project_color(value: &str) -> Option<Hsla> {
  let digits = value.strip_prefix('#')?;
  (digits.len() == 6).then(|| u32::from_str_radix(digits, 16).ok()).flatten().map(hex)
}

impl Colors {
  /// Build the application palette for dark appearance.
  fn dark() -> Self {
    Self {
      background: hex(0x0d1117),
      text: hex(0xe6edf3),
      text_secondary: hex(0x7d8590),
      surface: hex(0x010409),
      surface_alt: hex(0x151b23),
      widget: hex(0x161b22),
      secondary_button: hex(0x282e33),
      secondary_button_hover: hex(0x30363d),
      secondary_button_text: hex(0xc9d1d9),
      scrollbar_thumb: hex_alpha(0x8b949e33),
      scrollbar_thumb_hover: hex_alpha(0x8b949e3d),
      editor_selection: hex(0x264f78),
      editor_whitespace: hex(0x484f58),
      editor_fold: hex_alpha(0x6e76811a),
      editor_line_number: hex(0x6e7681),
      ignored: hex(0x6e7681),
      gutter_added: hex_alpha(0x2ea04366),
      gutter_deleted: hex_alpha(0xf8514966),
      border: hex(0x30363d),
      control_border: hex(0x30363d),
      selected: hex_alpha(0x388bfd26),
      selected_hover: hex(0x1f3a5c),
      explorer_guide: hex(0x21262d),
      explorer_selected: hex_alpha(0x6e768166),
      explorer_selected_text: hex(0xe6edf3),
      activity_accent: hex(0xf0883e),
      hover: hex_alpha(0x6e76811a),
      rail: hex(0x0d1117),
      rail_hover: hex(0x151b23),
      rail_item_hover: hex(0x212830),
      rail_text: hex(0x7d8590),
      accent: hex(0x1f6feb),
      accent_hover: hex(0x1c62d2),
      on_accent: hex(0xffffff),
      primary_button: hex(0x238636),
      primary_button_hover: hex(0x2ea043),
      primary_button_active: hex(0x216e39),
      link: hex(0x2f81f7),
      link_hover: hex(0x2f81f7),
      new: hex(0x3fb950),
      deleted: hex(0xf85149),
      modified: hex(0xd29922),
      gutter_modified: hex_alpha(0xbb800966),
      renamed: hex(0x4493f8),
      conflicted: hex(0xdb6d28),
      diff_added: hex_alpha(0x23863626),
      diff_removed: hex_alpha(0xda363326),
      diff_added_gutter: hex_alpha(0x23863626),
      diff_removed_gutter: hex_alpha(0xda363326),
      diff_added_word: hex_alpha(0x3fb9504d),
      diff_removed_word: hex_alpha(0xff7b724d),
      diff_band: hex(0x388bfd).opacity(0.15),
      diff_band_button: hex(0x388bfd).opacity(0.3),
      diff_band_text: hex(0x9ecbff),
    }
  }

  /// Build the application palette for light appearance.
  fn light() -> Self {
    let text = hex(0x1f2328);
    let rail_hover = hex(0xeaeef2);
    Self {
      background: hex(0xffffff),
      text,
      text_secondary: hex(0x656d76),
      surface: hex(0xf6f8fa),
      surface_alt: hex(0xf6f8fa),
      widget: hex(0xffffff),
      secondary_button: hex(0xebecf0),
      secondary_button_hover: hex(0xf3f4f6),
      secondary_button_text: hex(0x24292f),
      scrollbar_thumb: hex_alpha(0x8c959f33),
      scrollbar_thumb_hover: hex_alpha(0x8c959f3d),
      editor_selection: hex(0xadd6ff),
      editor_whitespace: hex(0xafb8c1),
      editor_fold: hex_alpha(0x6e77811a),
      editor_line_number: hex(0x8c959f),
      ignored: hex(0x6e7781),
      gutter_added: hex_alpha(0x4ac26b66),
      gutter_deleted: hex_alpha(0xff818266),
      border: hex(0xd0d7de),
      control_border: hex(0xd0d7de),
      selected: hex(0xddf4ff),
      selected_hover: hex(0xc4e7fb),
      explorer_guide: hex(0xd8dee4),
      explorer_selected: hex_alpha(0xafb8c133),
      explorer_selected_text: text,
      activity_accent: hex(0xbc4c00),
      hover: hex_alpha(0xeaeef280),
      rail: hex(0xffffff),
      rail_hover,
      rail_item_hover: hex(0xd1d9e0),
      rail_text: hex(0x656d76),
      accent: hex(0x0969da),
      accent_hover: hex(0x0759bd),
      on_accent: hex(0xffffff),
      primary_button: hex(0x1f883d),
      primary_button_hover: hex(0x1a7f37),
      primary_button_active: hex(0x116329),
      link: hex(0x0969da),
      link_hover: hex(0x0969da),
      new: hex(0x1a7f37),
      deleted: hex(0xcf222e),
      modified: hex(0x9a6700),
      gutter_modified: hex_alpha(0xd4a72c66),
      renamed: hex(0x0969da),
      conflicted: hex(0xbc4c00),
      diff_added: hex_alpha(0xaceebb4d),
      diff_removed: hex_alpha(0xffcecb4d),
      diff_added_gutter: hex_alpha(0xaceebb4d),
      diff_removed_gutter: hex_alpha(0xffcecb4d),
      diff_added_word: hex_alpha(0x6fdd8b80),
      diff_removed_word: hex_alpha(0xff818266),
      diff_band: hex(0xddf4ff),
      diff_band_button: hex(0xb6e3ff),
      diff_band_text: hex(0x0550ae),
    }
  }
}

/// The luminance of a color as WCAG defines it, from its sRGB channels.
fn luminance(color: Hsla) -> f32 {
  let rgb = color.to_rgb();
  let linear = |channel: f32| if channel <= 0.03928 { channel / 12.92 } else { ((channel + 0.055) / 1.055).powf(2.4) };
  0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b)
}

/// The contrast ratio of two opaque colors, from 1 (the same) to 21 (black on white).
pub fn contrast_ratio(a: Hsla, b: Hsla) -> f32 {
  let (a, b) = (luminance(a), luminance(b));
  (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The text pairs of one appearance that are read often, each with its contrast ratio and the least it should have.
pub fn palette_contrast(dark: bool) -> Vec<(&'static str, f32, f32)> {
  contrast_of(dark, &ThemeColors::new())
}

/// [`palette_contrast`] with a user's changes, to warn where they make text hard to read.
pub fn contrast_of(dark: bool, changes: &ThemeColors) -> Vec<(&'static str, f32, f32)> {
  let c = palette(dark, Some(changes));
  vec![
    ("text on the window", contrast_ratio(c.text, c.background), 7.0),
    ("text on a panel", contrast_ratio(c.text, c.surface), 7.0),
    ("text on a raised surface", contrast_ratio(c.text, c.surface_alt), 7.0),
    ("secondary text on the window", contrast_ratio(c.text_secondary, c.background), 4.5),
    ("secondary text on a panel", contrast_ratio(c.text_secondary, c.surface), 4.5),
    ("secondary button text", contrast_ratio(c.secondary_button_text, c.secondary_button), 4.5),
  ]
}

/// The user's color changes, kept where drawing code can reach them.
struct CustomColors(ThemeColors);

impl Global for CustomColors {}

/// The built-in colors of one appearance with the user's changes.
fn palette(dark: bool, changes: Option<&ThemeColors>) -> Colors {
  let mut colors = if dark { Colors::dark() } else { Colors::light() };
  let mode = if dark { "dark." } else { "light." };
  for (key, value) in changes.into_iter().flatten() {
    let (Some(token), Some(color)) = (key.strip_prefix(mode), project_color(value)) else { continue };
    if let Some(slot) = colors.slot(token) {
      *slot = color;
    }
  }
  colors
}

impl Colors {
  /// The color a theme file names.
  fn slot(&mut self, token: &str) -> Option<&mut Hsla> {
    Some(match token {
      "background" => &mut self.background,
      "text" => &mut self.text,
      "text_secondary" => &mut self.text_secondary,
      "surface" => &mut self.surface,
      "surface_alt" => &mut self.surface_alt,
      "widget" => &mut self.widget,
      "border" => &mut self.border,
      "accent" => &mut self.accent,
      "link" => &mut self.link,
      "new" => &mut self.new,
      "deleted" => &mut self.deleted,
      "modified" => &mut self.modified,
      _ => return None,
    })
  }
}

/// The color a token has in one appearance with the changes applied, for the editor's swatch.
pub(crate) fn default_color(dark: bool, token: &str, changes: &ThemeColors) -> Hsla {
  let mut colors = palette(dark, Some(changes));
  colors.slot(token).map(|color| *color).unwrap_or_default()
}

/// The colors for the appearance that is showing.
pub(crate) fn colors(cx: &App) -> Colors {
  palette(cx.theme().is_dark(), cx.try_global::<CustomColors>().map(|custom| &custom.0))
}

/// Applies the chosen appearance (the system's, unless the user picked one) with the app's colors and fonts.
pub(crate) fn apply_theme(choice: ThemeChoice, font: FontChoice, code_font_size: u32, changes: &ThemeColors, window: &mut Window, cx: &mut App) {
  cx.set_global(CustomColors(changes.clone()));
  match choice {
    ThemeChoice::System => Theme::sync_system_appearance(Some(window), cx),
    ThemeChoice::Light => Theme::change(ThemeMode::Light, Some(window), cx),
    ThemeChoice::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
  }
  let c = colors(cx);
  let dark = cx.theme().is_dark();
  Theme::update(cx, |theme| {
    theme.font_family = font.sans_family().into();
    theme.mono_font_family = font.mono_family().into();
    theme.mono_font_size = px(code_font_size as f32);
    // Dialogs and notifications are rounded with `radius_lg`; fields, buttons and menu items with `radius`.
    theme.radius = px(6.);
    theme.radius_lg = px(10.);
    // A focused control only tints its border; the Kit's extra ring around it is off.
    theme.focus_ring = false;
    theme.notification.width = px(360.);
    let style = &mut std::sync::Arc::make_mut(&mut theme.highlight_theme).style;
    style.editor_background = Some(c.background);
    style.editor_foreground = Some(c.text);
    style.editor_gutter_background = Some(c.background);
    style.editor_active_line = Some(c.hover);
    // The editor paints visible whitespace and inactive line numbers through the syntax theme.
    style.editor_line_number = Some(c.editor_line_number);
    style.editor_invisible = Some(c.editor_whitespace);
    style.editor_active_line_number = Some(c.text);
    // Use the editor widget surface for diagnostic cards while retaining severity colors for underlines.
    if let Ok(mut status) = serde_json::to_value(&style.status) {
      status["error.background"] = serde_json::json!(c.widget);
      status["error.border"] = serde_json::json!(c.border);
      status["warning.background"] = serde_json::json!(c.widget);
      status["warning.border"] = serde_json::json!(c.border);
      if let Ok(status) = serde_json::from_value(status) {
        style.status = status;
      }
    }
    crate::syntax::apply_palette(&mut style.syntax, c.text, dark);

    let colors = &mut theme.colors;
    colors.background = c.background;
    colors.foreground = c.text;
    colors.sidebar = c.surface;
    colors.sidebar_foreground = c.text;
    colors.sidebar_border = c.border;
    colors.sidebar_accent = c.explorer_selected;
    colors.sidebar_accent_foreground = c.text;
    colors.sidebar_primary = c.accent;
    colors.sidebar_primary_foreground = c.on_accent;
    colors.border = c.border;
    colors.input = c.control_border;
    colors.title_bar = c.rail;
    colors.title_bar_border = c.border;
    colors.status_bar = c.rail;
    colors.status_bar_border = c.border;
    colors.group_box = c.surface;
    colors.group_box_foreground = c.text;
    colors.tab = c.surface;
    colors.tab_bar = c.surface;
    colors.tab_bar_segmented = c.surface_alt;
    colors.tab_foreground = c.text_secondary;
    colors.tab_active_foreground = c.text;
    // A switch that is off is a gray track.
    colors.switch = c.rail_item_hover;
    colors.tab_active = c.background;
    // Quick Input, menus and editor widgets use the reference overlay background.
    colors.popover = c.widget;
    colors.popover_foreground = c.text;
    colors.muted = c.surface_alt;
    colors.muted_foreground = c.text_secondary;
    colors.secondary = c.surface_alt;
    colors.secondary_foreground = c.text;
    // The Kit command list uses the accent fill for its selected row.
    colors.accent = c.explorer_selected;
    colors.accent_foreground = c.text;
    colors.primary = c.accent;
    colors.primary_hover = c.accent_hover;
    colors.primary_active = c.accent;
    colors.primary_foreground = c.on_accent;
    colors.button_primary = c.primary_button;
    colors.button_primary_hover = c.primary_button_hover;
    colors.button_primary_active = c.primary_button_active;
    colors.button_primary_foreground = c.on_accent;
    colors.button_secondary = c.secondary_button;
    colors.button_secondary_hover = c.secondary_button_hover;
    colors.button_secondary_active = c.selected;
    colors.button_secondary_foreground = c.secondary_button_text;
    colors.ring = c.accent;
    colors.caret = c.link;
    colors.link = c.link;
    colors.link_hover = c.link_hover;
    colors.link_active = c.link_hover;
    colors.list = c.surface;
    colors.list_even = c.surface;
    colors.list_hover = c.hover;
    colors.list_active = c.explorer_selected;
    colors.list_head = c.surface_alt;
    colors.list_active_border = c.link;
    colors.table = c.background;
    colors.table_even = c.surface;
    colors.table_head = c.surface_alt;
    colors.table_head_foreground = c.text_secondary;
    colors.table_hover = c.hover;
    colors.table_active = c.selected;
    colors.table_active_border = c.link;
    colors.table_row_border = c.border;
    colors.scrollbar_thumb = c.scrollbar_thumb;
    colors.scrollbar_thumb_hover = c.scrollbar_thumb_hover;
    colors.success = c.new;
    colors.danger = c.deleted;
    colors.warning = c.modified;
    colors.info = c.link;
    colors.selection = c.editor_selection;
  });
  window.refresh();
}
