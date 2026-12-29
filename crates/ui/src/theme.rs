//! The app's light and dark colors and fonts, switched with the system appearance.
//! The colors of the built-in themes are in `themes/*.json`; the GitHub one follows the GitHub Default editor themes
//! (https://github.com/primer/github-vscode-theme).

/// The built-in themes, read from the JSON files in `themes/`.
mod builtin;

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
#[derive(Clone, Copy, Default)]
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

/// A stored `#rrggbb` color.
pub(crate) fn project_color(value: &str) -> Option<Hsla> {
  let digits = value.strip_prefix('#')?;
  (digits.len() == 6).then(|| u32::from_str_radix(digits, 16).ok()).flatten().map(|color| rgb(color).into())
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
    (tr("themeTextOnTheWindow"), c.text, c.background, body),
    (tr("themeTextOnAPanel"), c.text, c.surface, body),
    (tr("themeTextRaisedSurface"), c.text, c.surface_alt, body),
    (tr("themeTextOnAPopup"), c.text, c.widget, body),
    (tr("themeSecondaryText"), c.text_secondary, c.background, text),
    (tr("themeSecondaryTextPanel"), c.text_secondary, c.surface, text),
    (tr("themeSecondaryTextRaised"), c.text_secondary, c.surface_alt, text),
    (tr("themeSecondaryTextPopup"), c.text_secondary, c.widget, text),
    (tr("themeTitleBandText"), c.rail_text, c.rail, text),
    (tr("themeSecondaryButton"), c.secondary_button_text, c.secondary_button, text),
    (tr("themeHoveredSecondary"), c.secondary_button_text, c.secondary_button_hover, text),
    (tr("themeTextAccentColor"), c.on_accent, c.accent, text),
    (tr("themePrimaryButtonText"), c.on_accent, c.primary_button, text),
    (tr("themeHoveredPrimary"), c.on_accent, c.primary_button_hover, text),
    (tr("themePressedPrimary"), c.on_accent, c.primary_button_active, text),
    (tr("themeALinkOnTheWindow"), c.link, c.background, text),
    (tr("themeALinkOnAPanel"), c.link, c.surface, text),
    (tr("themeALinkOnAPopup"), c.link, c.widget, text),
    (tr("themeTheMarkOfANewFile"), c.new, c.surface, text),
    (tr("themeMarkDeletedFile"), c.deleted, c.surface, text),
    (tr("themeMarkModifiedFile"), c.modified, c.surface, text),
    (tr("themeMarkRenamedFile"), c.renamed, c.surface, text),
    (tr("themeMarkConflicted"), c.conflicted, c.surface, text),
    (tr("themeTextSelectedRow"), c.text, c.selected, text),
    (tr("themeTextSelectedFile"), c.explorer_selected_text, c.explorer_selected, text),
    (tr("themeTextOnAnAddedLine"), c.text, c.diff_added, text),
    (tr("themeTextRemovedLine"), c.text, c.diff_removed, text),
    (tr("themeTextFoldedDiff"), c.diff_band_text, c.diff_band, text),
    (tr("themeFocusOutline"), focus_color(&c), c.background, shape),
    (tr("themeFocusOutlinePanel"), focus_color(&c), c.surface, shape),
  ];
  pairs.into_iter().map(|(name, fore, back, least)| (name, on(fore, back), least)).collect()
}

/// The chosen palette and the user's color changes, kept where drawing code can reach them.
struct CustomColors(PaletteChoice, ThemeColors);

impl Global for CustomColors {}

/// The built-in colors of one appearance with the user's changes.
pub(crate) fn palette(family: PaletteChoice, dark: bool, changes: Option<&ThemeColors>) -> Colors {
  let mut colors = builtin::appearance(family, dark).colors;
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
      "secondary_button" => &mut self.secondary_button,
      "secondary_button_hover" => &mut self.secondary_button_hover,
      "secondary_button_text" => &mut self.secondary_button_text,
      "scrollbar_thumb" => &mut self.scrollbar_thumb,
      "scrollbar_thumb_hover" => &mut self.scrollbar_thumb_hover,
      "editor_selection" => &mut self.editor_selection,
      "editor_whitespace" => &mut self.editor_whitespace,
      "editor_fold" => &mut self.editor_fold,
      "editor_line_number" => &mut self.editor_line_number,
      "ignored" => &mut self.ignored,
      "gutter_added" => &mut self.gutter_added,
      "gutter_deleted" => &mut self.gutter_deleted,
      "border" => &mut self.border,
      "control_border" => &mut self.control_border,
      "selected" => &mut self.selected,
      "selected_hover" => &mut self.selected_hover,
      "explorer_guide" => &mut self.explorer_guide,
      "explorer_selected" => &mut self.explorer_selected,
      "explorer_selected_text" => &mut self.explorer_selected_text,
      "hover" => &mut self.hover,
      "rail" => &mut self.rail,
      "rail_hover" => &mut self.rail_hover,
      "rail_item_hover" => &mut self.rail_item_hover,
      "rail_text" => &mut self.rail_text,
      "accent" => &mut self.accent,
      "accent_hover" => &mut self.accent_hover,
      "on_accent" => &mut self.on_accent,
      "primary_button" => &mut self.primary_button,
      "primary_button_hover" => &mut self.primary_button_hover,
      "primary_button_active" => &mut self.primary_button_active,
      "link" => &mut self.link,
      "link_hover" => &mut self.link_hover,
      "new" => &mut self.new,
      "deleted" => &mut self.deleted,
      "modified" => &mut self.modified,
      "gutter_modified" => &mut self.gutter_modified,
      "renamed" => &mut self.renamed,
      "conflicted" => &mut self.conflicted,
      "diff_added" => &mut self.diff_added,
      "diff_removed" => &mut self.diff_removed,
      "diff_added_gutter" => &mut self.diff_added_gutter,
      "diff_removed_gutter" => &mut self.diff_removed_gutter,
      "diff_added_word" => &mut self.diff_added_word,
      "diff_removed_word" => &mut self.diff_removed_word,
      "diff_band" => &mut self.diff_band,
      "diff_band_button" => &mut self.diff_band_button,
      "diff_band_text" => &mut self.diff_band_text,
      _ => return None,
    })
  }
}

/// The color a token has in one appearance with the changes applied, for the editor's swatch.
pub(crate) fn default_color(family: PaletteChoice, dark: bool, token: &str, changes: &ThemeColors) -> Hsla {
  let mut colors = palette(family, dark, Some(changes));
  colors.slot(token).map(|color| *color).unwrap_or_default()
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
  // Kept in step with the blur: its layer lies on the blurred one, so it goes when the window stops being see-through.
  #[cfg(target_os = "macos")]
  crate::window_dimming::sync(see_through && preferences.window_auto_dim);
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
    // Some themes have their own colors for the four tokens they name.
    if let Some(tokens) = builtin::appearance(family, dark).syntax {
      crate::syntax::apply_tokens(&mut style.syntax, tokens);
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
    // Every modal dims the window by the same amount.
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
