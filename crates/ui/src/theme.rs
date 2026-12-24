//! The app's light and dark colors and fonts, switched with the system appearance.
//! The GitHub palettes follow the GitHub Default editor themes (https://github.com/primer/github-vscode-theme).

use crate::strings::tr;
use gpui_kit::{
  component::{ActiveTheme as _, Theme, ThemeMode},
  Global, WindowBackgroundAppearance, *,
};
use ws_storage::{PaletteChoice, Preferences, ThemeChoice, ThemeColors};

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
      border: hex_alpha(0x8b949e26),
      control_border: hex_alpha(0x8b949e3d),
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
      primary_button_hover: hex(0x1f7a31),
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
      border: hex_alpha(0xafb8c159),
      control_border: hex_alpha(0xafb8c18c),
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

// The Carbon palettes: the Synara theme of https://github.com/Emanuele-web04/synara. Near-black or white surfaces, an orange
// accent and ink-colored primary buttons; the fills and lines are Synara's mixes of the ink into the surface.
impl Colors {
  /// Build the Carbon palette for dark appearance.
  fn carbon_dark() -> Self {
    Self {
      background: hex(0x111111),
      text: hex(0xfcfcfc),
      text_secondary: hex(0xa0a5ac),
      surface: hex(0x111111),
      surface_alt: hex(0x171717),
      widget: hex(0x171717),
      secondary_button: hex(0x1a1a1a),
      secondary_button_hover: hex(0x202020),
      secondary_button_text: hex(0xfcfcfc),
      scrollbar_thumb: hex_alpha(0xffffff12),
      scrollbar_thumb_hover: hex_alpha(0xffffff24),
      editor_selection: hex_alpha(0xf580563d),
      editor_whitespace: hex(0x414345),
      editor_fold: hex_alpha(0xfcfcfc0a),
      editor_line_number: hex(0x5a5c60),
      ignored: hex(0x74777c),
      gutter_added: hex_alpha(0x00a24066),
      gutter_deleted: hex_alpha(0xe02e2a66),
      border: hex_alpha(0xfcfcfc12),
      control_border: hex_alpha(0xfcfcfc1e),
      selected: hex_alpha(0xfcfcfc0e),
      selected_hover: hex(0x252525),
      explorer_guide: hex_alpha(0xfcfcfc12),
      explorer_selected: hex_alpha(0xfcfcfc12),
      explorer_selected_text: hex(0xfcfcfc),
      activity_accent: hex(0xf2612d),
      hover: hex_alpha(0xfcfcfc0a),
      rail: hex(0x111111),
      rail_hover: hex(0x1a1a1a),
      rail_item_hover: hex(0x2a2a2a),
      rail_text: hex(0xa0a5ac),
      accent: hex(0xf2612d),
      accent_hover: hex(0xd95728),
      on_accent: hex(0x111111),
      primary_button: hex(0xfcfcfc),
      primary_button_hover: hex(0xe5e5e5),
      primary_button_active: hex(0xcfcfcf),
      link: hex(0xf58056),
      link_hover: hex(0xf79a78),
      new: hex(0x47bc75),
      deleted: hex(0xe96865),
      modified: hex(0xf5b44a),
      gutter_modified: hex_alpha(0xf5b44a66),
      renamed: hex(0xb06dff),
      conflicted: hex(0xf58056),
      diff_added: hex_alpha(0x00a2403b),
      diff_removed: hex_alpha(0xe02e2a3b),
      diff_added_gutter: hex_alpha(0x00a2403b),
      diff_removed_gutter: hex_alpha(0xe02e2a3b),
      diff_added_word: hex_alpha(0x00a24059),
      diff_removed_word: hex_alpha(0xe02e2a59),
      diff_band: hex_alpha(0xfcfcfc0a),
      diff_band_button: hex_alpha(0xfcfcfc14),
      diff_band_text: hex(0xa0a5ac),
    }
  }

  /// Build the Carbon palette for light appearance.
  fn carbon_light() -> Self {
    Self {
      background: hex(0xffffff),
      text: hex(0x0d0d0d),
      text_secondary: hex(0x5f6266),
      surface: hex(0xffffff),
      surface_alt: hex(0xf8f8f8),
      widget: hex(0xffffff),
      secondary_button: hex(0xf8f8f8),
      secondary_button_hover: hex(0xf0f0f0),
      secondary_button_text: hex(0x0d0d0d),
      scrollbar_thumb: hex_alpha(0x0000001a),
      scrollbar_thumb_hover: hex_alpha(0x0000002e),
      editor_selection: hex_alpha(0xc746143d),
      editor_whitespace: hex(0xc9cacb),
      editor_fold: hex_alpha(0x0d0d0d08),
      editor_line_number: hex(0x909295),
      ignored: hex(0x787a7e),
      gutter_added: hex_alpha(0x00a24066),
      gutter_deleted: hex_alpha(0xe02e2a66),
      border: hex_alpha(0x0d0d0d12),
      control_border: hex_alpha(0x0d0d0d1f),
      selected: hex_alpha(0x0d0d0d0d),
      selected_hover: hex(0xe7e7e7),
      explorer_guide: hex_alpha(0x0d0d0d12),
      explorer_selected: hex_alpha(0x0d0d0d0f),
      explorer_selected_text: hex(0x0d0d0d),
      activity_accent: hex(0xc74614),
      hover: hex_alpha(0x0d0d0d08),
      rail: hex(0xffffff),
      rail_hover: hex(0xf3f3f3),
      rail_item_hover: hex(0xe7e7e7),
      rail_text: hex(0x5f6266),
      accent: hex(0xc74614),
      accent_hover: hex(0xb33f12),
      on_accent: hex(0xffffff),
      primary_button: hex(0x0d0d0d),
      primary_button_hover: hex(0x252525),
      primary_button_active: hex(0x3d3d3d),
      link: hex(0xc74614),
      link_hover: hex(0xa93b11),
      new: hex(0x047a32),
      deleted: hex(0xc4221f),
      modified: hex(0xa65a00),
      gutter_modified: hex_alpha(0xd9770666),
      renamed: hex(0x751ed9),
      conflicted: hex(0xc74614),
      diff_added: hex_alpha(0x00a24026),
      diff_removed: hex_alpha(0xe02e2a26),
      diff_added_gutter: hex_alpha(0x00a24026),
      diff_removed_gutter: hex_alpha(0xe02e2a26),
      diff_added_word: hex_alpha(0x00a24040),
      diff_removed_word: hex_alpha(0xe02e2a40),
      diff_band: hex_alpha(0x0d0d0d08),
      diff_band_button: hex_alpha(0x0d0d0d0f),
      diff_band_text: hex(0x5f6266),
    }
  }
}

impl Colors {
  /// Build the product's own palette for dark appearance: near-black surfaces, a blue accent and a thin, light border.
  fn own_dark() -> Self {
    Self {
      background: hex(0x0a0a0a),
      text: hex(0xf5f5f5),
      text_secondary: hex(0x818181),
      surface: hex(0x000000),
      surface_alt: hex(0x111111),
      widget: hex(0x111111),
      secondary_button: hex(0x141414),
      secondary_button_hover: hex(0x1a1a1a),
      secondary_button_text: hex(0xf5f5f5),
      scrollbar_thumb: hex(0x222222),
      scrollbar_thumb_hover: hex(0x363636),
      editor_selection: hex(0x343a47),
      editor_whitespace: hex(0x2c2c2c),
      editor_fold: hex_alpha(0xf5f5f50d),
      editor_line_number: hex(0x626262),
      ignored: hex(0x6c6c6c),
      gutter_added: hex_alpha(0x34d39966),
      gutter_deleted: hex_alpha(0xfb414a66),
      border: hex_alpha(0xf5f5f514),
      control_border: hex_alpha(0xf5f5f51f),
      selected: hex_alpha(0xf5f5f514),
      selected_hover: hex(0x1f1f1f),
      explorer_guide: hex_alpha(0xf5f5f512),
      explorer_selected: hex_alpha(0xf5f5f51a),
      explorer_selected_text: hex(0xf5f5f5),
      activity_accent: hex(0xfe9a00),
      hover: hex_alpha(0xf5f5f50d),
      rail: hex(0x000000),
      rail_hover: hex(0x111111),
      rail_item_hover: hex(0x1f1f1f),
      rail_text: hex(0xa3a3a3),
      accent: hex(0x346bf1),
      accent_hover: hex(0x3061d9),
      on_accent: hex(0xffffff),
      primary_button: hex(0x346bf1),
      primary_button_hover: hex(0x3061d9),
      primary_button_active: hex(0x2a55bf),
      link: hex(0x51a2ff),
      link_hover: hex(0x7ab8ff),
      new: hex(0x34d399),
      deleted: hex(0xff6467),
      modified: hex(0xffb900),
      gutter_modified: hex_alpha(0xffb90066),
      renamed: hex(0x51a2ff),
      conflicted: hex(0xfe9a00),
      diff_added: hex_alpha(0x34d3991c),
      diff_removed: hex_alpha(0xfb414a1c),
      diff_added_gutter: hex_alpha(0x34d3991c),
      diff_removed_gutter: hex_alpha(0xfb414a1c),
      diff_added_word: hex_alpha(0x34d39940),
      diff_removed_word: hex_alpha(0xfb414a40),
      diff_band: hex_alpha(0xf5f5f50d),
      diff_band_button: hex_alpha(0xf5f5f51a),
      diff_band_text: hex(0xa3a3a3),
    }
  }

  /// Build the product's own palette for light appearance.
  fn own_light() -> Self {
    Self {
      background: hex(0xfcfcfc),
      text: hex(0x27272a),
      text_secondary: hex(0x6b6b75),
      surface: hex(0xfafafa),
      surface_alt: hex(0xf4f4f5),
      widget: hex(0xffffff),
      secondary_button: hex(0xf4f4f5),
      secondary_button_hover: hex(0xe4e4e7),
      secondary_button_text: hex(0x27272a),
      scrollbar_thumb: hex(0xd6d6d6),
      scrollbar_thumb_hover: hex(0xbdbdbd),
      editor_selection: hex(0xd0d6dd),
      editor_whitespace: hex(0xd4d4d8),
      editor_fold: hex_alpha(0x27272a08),
      editor_line_number: hex(0xa1a1aa),
      ignored: hex(0x8b8b93),
      gutter_added: hex_alpha(0x05966966),
      gutter_deleted: hex_alpha(0xc1000766),
      border: hex_alpha(0x27272a1f),
      control_border: hex_alpha(0x27272a33),
      selected: hex_alpha(0x27272a0e),
      selected_hover: hex(0xe4e4e7),
      explorer_guide: hex_alpha(0x27272a12),
      explorer_selected: hex_alpha(0x27272a11),
      explorer_selected_text: hex(0x27272a),
      activity_accent: hex(0xbb4d00),
      hover: hex_alpha(0x27272a08),
      rail: hex(0xfafafa),
      rail_hover: hex(0xf4f4f5),
      rail_item_hover: hex(0xe4e4e7),
      rail_text: hex(0x6b6b75),
      accent: hex(0x1b4ed8),
      accent_hover: hex(0x3160db),
      on_accent: hex(0xffffff),
      primary_button: hex(0x1b4ed8),
      primary_button_hover: hex(0x3160db),
      primary_button_active: hex(0x163fae),
      link: hex(0x1b4ed8),
      link_hover: hex(0x3160db),
      new: hex(0x047857),
      deleted: hex(0xc10007),
      modified: hex(0xbb4d00),
      gutter_modified: hex_alpha(0xbb4d0066),
      renamed: hex(0x1b4ed8),
      conflicted: hex(0xbb4d00),
      diff_added: hex_alpha(0x0596691c),
      diff_removed: hex_alpha(0xc100071a),
      diff_added_gutter: hex_alpha(0x0596691c),
      diff_removed_gutter: hex_alpha(0xc100071a),
      diff_added_word: hex_alpha(0x05966940),
      diff_removed_word: hex_alpha(0xc1000738),
      diff_band: hex_alpha(0x27272a08),
      diff_band_button: hex_alpha(0x27272a11),
      diff_band_text: hex(0x5d5d66),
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

/// The outline of a focused control. A black or white accent would draw a stark line round a focused field, so those themes use a
/// calm gray tint of the text instead, strong enough to be seen.
fn focus_color(colors: &Colors) -> Hsla {
  if colors.accent.l > 0.8 || colors.accent.l < 0.15 {
    colors.text_secondary.opacity(0.8)
  } else {
    colors.accent
  }
}

/// A translucent color as it looks on an opaque one behind it.
fn blended(color: Hsla, behind: Hsla) -> Hsla {
  let (top, under) = (color.to_rgb(), behind.to_rgb());
  let mix = |top_channel: f32, under_channel: f32| top_channel * top.a + under_channel * (1.0 - top.a);
  Rgba { r: mix(top.r, under.r), g: mix(top.g, under.g), b: mix(top.b, under.b), a: 1.0 }.into()
}

/// The pairs of one appearance that are read often, each with its contrast ratio and the least it should have.
pub fn palette_contrast(family: PaletteChoice, dark: bool) -> Vec<(&'static str, f32, f32)> {
  contrast_of(family, dark, &ThemeColors::new())
}

/// [`palette_contrast`] with a user's changes, to warn where they make text or the focus outline hard to see.
pub fn contrast_of(family: PaletteChoice, dark: bool, changes: &ThemeColors) -> Vec<(&'static str, f32, f32)> {
  let c = palette(family, dark, Some(changes));
  // Body text aims at the strict level, other text at the usual one, and outlines at the level for shapes (WCAG 1.4.11).
  let (body, text, shape) = (7.0, 4.5, 3.0);
  // Fills and lines with transparency are judged as they look on what is behind them.
  let on = |fore: Hsla, back: Hsla| {
    let back = blended(back, c.background);
    contrast_ratio(blended(fore, back), back)
  };
  let pairs = [
    (tr("text on the window"), c.text, c.background, body),
    (tr("text on a panel"), c.text, c.surface, body),
    (tr("text on a raised surface"), c.text, c.surface_alt, body),
    (tr("text on a popup"), c.text, c.widget, body),
    (tr("secondary text on the window"), c.text_secondary, c.background, text),
    (tr("secondary text on a panel"), c.text_secondary, c.surface, text),
    (tr("secondary text on a raised surface"), c.text_secondary, c.surface_alt, text),
    (tr("secondary text on a popup"), c.text_secondary, c.widget, text),
    (tr("title band text"), c.rail_text, c.rail, text),
    (tr("secondary button text"), c.secondary_button_text, c.secondary_button, text),
    (tr("hovered secondary button text"), c.secondary_button_text, c.secondary_button_hover, text),
    (tr("text on the accent color"), c.on_accent, c.accent, text),
    (tr("primary button text"), c.on_accent, c.primary_button, text),
    (tr("hovered primary button text"), c.on_accent, c.primary_button_hover, text),
    (tr("pressed primary button text"), c.on_accent, c.primary_button_active, text),
    (tr("a link on the window"), c.link, c.background, text),
    (tr("a link on a panel"), c.link, c.surface, text),
    (tr("a link on a popup"), c.link, c.widget, text),
    (tr("the mark of a new file"), c.new, c.surface, text),
    (tr("the mark of a deleted file"), c.deleted, c.surface, text),
    (tr("the mark of a modified file"), c.modified, c.surface, text),
    (tr("the mark of a renamed file"), c.renamed, c.surface, text),
    (tr("the mark of a conflicted file"), c.conflicted, c.surface, text),
    (tr("text of a selected row"), c.text, c.selected, text),
    (tr("text of a selected file"), c.explorer_selected_text, c.explorer_selected, text),
    (tr("text on an added line"), c.text, c.diff_added, text),
    (tr("text on a removed line"), c.text, c.diff_removed, text),
    (tr("the text of folded diff lines"), c.diff_band_text, c.diff_band, text),
    (tr("the focus outline on the window"), focus_color(&c), c.background, shape),
    (tr("the focus outline on a panel"), focus_color(&c), c.surface, shape),
  ];
  pairs.into_iter().map(|(name, fore, back, least)| (name, on(fore, back), least)).collect()
}

/// The chosen palette and the user's color changes, kept where drawing code can reach them.
struct CustomColors(PaletteChoice, ThemeColors);

impl Global for CustomColors {}

/// The built-in colors of one appearance with the user's changes.
pub(crate) fn palette(family: PaletteChoice, dark: bool, changes: Option<&ThemeColors>) -> Colors {
  let mut colors = match (family, dark) {
    (PaletteChoice::GitHub, true) => Colors::dark(),
    (PaletteChoice::GitHub, false) => Colors::light(),
    (PaletteChoice::Carbon, true) => Colors::carbon_dark(),
    (PaletteChoice::Carbon, false) => Colors::carbon_light(),
    (PaletteChoice::Own, true) => Colors::own_dark(),
    (PaletteChoice::Own, false) => Colors::own_light(),
  };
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
pub(crate) fn default_color(family: PaletteChoice, dark: bool, token: &str, changes: &ThemeColors) -> Hsla {
  let mut colors = palette(family, dark, Some(changes));
  colors.slot(token).map(|color| *color).unwrap_or_default()
}

/// The palette that is chosen, for drawing code whose colors are not among [`Colors`].
pub(crate) fn family(cx: &App) -> PaletteChoice {
  cx.try_global::<CustomColors>().map(|custom| custom.0).unwrap_or_default()
}

/// The colors for the appearance that is showing.
pub(crate) fn colors(cx: &App) -> Colors {
  let custom = cx.try_global::<CustomColors>();
  palette(custom.map(|custom| custom.0).unwrap_or_default(), cx.theme().is_dark(), custom.map(|custom| &custom.1))
}

/// Whether the window is see-through: only in the dark appearance, where text stays readable over the blurred desktop.
pub(crate) fn glass(cx: &App) -> bool {
  cx.try_global::<WindowOpacity>().is_some_and(|opacity| opacity.0 < 100) && cx.theme().is_dark()
}

/// The fill of a small raised part: a selected row, a chip, a field. An opaque color would sit on a see-through window as a patch
/// that does not take the tint behind it, so there it is a faint veil of the text color.
pub(crate) fn raised(color: Hsla, cx: &App) -> Hsla {
  match glass(cx) {
    true => colors(cx).text.opacity(0.07),
    false => color,
  }
}

/// The fill of a large surface of the window. In a see-through window it is left empty, so that the one translucent layer behind
/// everything shows: surfaces painted over each other would add up to a solid one.
pub(crate) fn surface(color: Hsla, cx: &App) -> Hsla {
  if glass(cx) {
    gpui_kit::transparent_black()
  } else {
    color
  }
}

/// The solid background of dialogs. The Kit paints a dialog with the window's layer, which is see-through over the glass; a dialog
/// is not a part of the window's surface, so it keeps a solid fill whatever the opacity. Set whenever the theme is applied.
static MODAL_FILL: std::sync::Mutex<Option<Hsla>> = std::sync::Mutex::new(None);

/// How much the window behind a modal is darkened.
pub(crate) const MODAL_SHADE: f32 = 0.55;

/// The solid background a dialog is drawn with, once a theme has been applied.
pub(crate) fn modal_fill() -> Option<Hsla> {
  *MODAL_FILL.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The chosen opacity of the window, in percent.
struct WindowOpacity(u32);

impl Global for WindowOpacity {}

/// Whether each window was last set to show the desktop through it.
#[derive(Default)]
struct SeeThroughWindows(std::collections::HashMap<gpui_kit::WindowId, bool>);

impl Global for SeeThroughWindows {}

/// Applies the chosen appearance (the system's, unless the user picked one) with the app's colors and fonts.
pub(crate) fn apply_theme(preferences: &Preferences, window: &mut Window, cx: &mut App) {
  let (font, code_font_size, family) = (preferences.font, preferences.code_font_size, preferences.palette);
  cx.set_global(CustomColors(family, preferences.theme_colors.clone()));
  match preferences.theme {
    ThemeChoice::System => Theme::sync_system_appearance(Some(window), cx),
    ThemeChoice::Light => Theme::change(ThemeMode::Light, Some(window), cx),
    ThemeChoice::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
  }
  let c = colors(cx);
  let dark = cx.theme().is_dark();
  *MODAL_FILL.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(c.background);
  cx.set_global(WindowOpacity(preferences.window_opacity));
  let see_through = glass(cx);
  // Setting it again makes the system rebuild the window's backing, which flickers while the opacity is dragged.
  let window_id = window.window_handle().window_id();
  if cx.default_global::<SeeThroughWindows>().0.insert(window_id, see_through) != Some(see_through) {
    window.set_background_appearance(if see_through { WindowBackgroundAppearance::Blurred } else { WindowBackgroundAppearance::Opaque });
  }
  let code_font = preferences.code_font.clone();
  Theme::update(cx, |theme| {
    theme.font_family = font.sans_family().into();
    theme.mono_font_family = if code_font.is_empty() { font.mono_family().into() } else { code_font.clone().into() };
    theme.mono_font_size = px(code_font_size as f32);
    // One roundness everywhere, that of the rail's buttons: dialogs and notifications (`radius_lg`) like fields, buttons and menus.
    theme.radius = px(6.);
    theme.radius_lg = px(6.);
    // A focused control only tints its border; the Kit's extra ring around it is off.
    theme.focus_ring = false;
    theme.notification.width = px(360.);
    // Notices come in at the top middle of the window, where they are seen; the Kit's default is the top right corner.
    theme.notification.placement = gpui_kit::Anchor::TopCenter;
    let style = &mut std::sync::Arc::make_mut(&mut theme.highlight_theme).style;
    // Over the glass the editor paints no fill of its own; its text is clipped beside the line numbers, not hidden under them.
    let editor_fill = if see_through { gpui_kit::transparent_black() } else { c.background };
    style.editor_background = Some(editor_fill);
    style.editor_gutter_background = Some(editor_fill);
    style.editor_foreground = Some(c.text);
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
    // Carbon colors code as Synara does, with its own colors over the shared ones.
    if family == PaletteChoice::Carbon {
      crate::syntax::apply_carbon(&mut style.syntax, dark);
    }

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
    // Every modal dims the window as much as the settings do.
    colors.overlay = gpui_kit::black().opacity(MODAL_SHADE);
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
    colors.ring = focus_color(&c);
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
  if see_through {
    // The window's one layer of color, painted by its root.
    let layer = c.background.opacity(preferences.window_opacity as f32 / 100.);
    Theme::update(cx, |theme| {
      theme.tokens.background = layer.into();
      // The strip of editor tabs lies on the same layer.
      theme.tokens.tab_bar = gpui_kit::transparent_black().into();
    });
  } else {
    Theme::update(cx, |theme| theme.tokens.background = c.background.into());
  }
  window.refresh();
}
