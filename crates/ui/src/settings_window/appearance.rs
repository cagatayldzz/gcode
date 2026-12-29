//! The Appearance page: the color scheme as three small pictures of the window, the themes as cards with a light and a dark ball, the
//! opacity of the window and the fonts with a preview of each.

use super::{card, row, SettingsWindow};
use crate::components::KeyboardStop as _;
use crate::strings::tr;
use crate::theme::{colors, palette, Colors};
use gpui_kit::{
  component::{button::Button, h_flex, label::Label, switch::Switch, v_flex, Icon, Sizable as _},
  *,
};
use ws_storage::{PaletteChoice, ThemeChoice, DEFAULT_CODE_FONT_SIZE, DEFAULT_EXPLORER_FONT_SIZE};

/// One part of the picture of a window: where it is (as fractions of the picture), how big, and its color.
fn part(left: f32, top: f32, width: f32, height: f32, fill: Hsla) -> Div {
  div().absolute().left(relative(left)).top(relative(top)).w(relative(width)).h(relative(height)).rounded_md().bg(fill)
}

/// A small picture of the window in the colors of `c`: the thread column at the left, a message and the text box in the middle and the
/// details card at the right.
fn window_picture(c: &Colors) -> Div {
  let line = c.text.opacity(0.18);
  div()
    .absolute()
    .inset_0()
    .bg(c.background)
    // The thread column.
    .child(div().absolute().left_0().top_0().bottom_0().w(relative(0.22)).bg(c.surface).border_r_1().border_color(c.border))
    .child(part(0.03, 0.08, 0.16, 0.08, c.surface_alt))
    .child(part(0.03, 0.22, 0.16, 0.07, c.selected))
    .child(part(0.03, 0.32, 0.16, 0.07, c.hover))
    .child(part(0.03, 0.42, 0.16, 0.07, c.hover))
    // A message and two lines of the answer.
    .child(part(0.5, 0.11, 0.24, 0.09, c.surface_alt))
    .child(part(0.27, 0.28, 0.34, 0.05, line))
    .child(part(0.27, 0.38, 0.26, 0.05, line))
    // The text box with its round send button.
    .child(part(0.26, 0.78, 0.68, 0.15, c.widget).border_1().border_color(c.border))
    .child(div().absolute().right(relative(0.08)).top(relative(0.8)).size_3().rounded_full().bg(c.accent))
    // The details card.
    .child(part(0.75, 0.08, 0.2, 0.46, c.widget).border_1().border_color(c.border))
}

/// A card of the color scheme: the picture of the window under the name, with a blue ring while it is the chosen one.
fn scheme_card(
  id: &'static str,
  label: &'static str,
  selected: bool,
  picture: Div,
  on_click: impl Fn(&mut Window, &mut App) + 'static,
  cx: &App,
) -> AnyElement {
  let c = colors(cx);
  v_flex()
    .id(id)
    .test_support()
    .keyboard_stop(cx)
    .aria_label(label)
    .flex_1()
    .min_w_0()
    .gap_2()
    .p_1p5()
    .rounded_md()
    .border_2()
    .border_color(if selected { c.accent } else { c.border })
    .bg(c.surface)
    .cursor_pointer()
    .child(div().relative().w_full().h_32().rounded_md().overflow_hidden().child(picture))
    .child(div().w_full().text_center().pb_1().child(Label::new(label)))
    .on_click(move |_, window, cx| on_click(window, cx))
    .into_any_element()
}

/// The ball of a theme in one appearance: a soft blend of its window color and its accent, with a thin edge.
fn theme_ball(family: PaletteChoice, dark: bool, selected: bool, cx: &App) -> Div {
  let c = palette(family, dark, None);
  let own = colors(cx);
  div()
    .relative()
    .size_12()
    .flex_none()
    .rounded_full()
    .border_2()
    .border_color(if selected { own.accent } else { gpui_kit::transparent_black() })
    .child(
      div()
        .size_full()
        .rounded_full()
        .overflow_hidden()
        .bg(linear_gradient(145., linear_color_stop(c.accent.opacity(0.85), 0.), linear_color_stop(c.background, 0.85)))
        .border_1()
        .border_color(if dark { gpui_kit::white().opacity(0.14) } else { gpui_kit::black().opacity(0.10) }),
    )
    // A small sun or moon in the corner says which appearance the ball shows.
    .child(
      div()
        .absolute()
        .right_neg_0p5()
        .bottom_neg_0p5()
        .size_4()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(own.widget)
        .border_1()
        .border_color(own.border)
        .child(Icon::empty().path(if dark { "icons/moon.svg" } else { "icons/sun.svg" }).size_2p5().text_color(own.text_secondary)),
    )
}

/// A card of a theme: a light and a dark ball over its name.
fn theme_card(
  id: &'static str,
  name: SharedString,
  family: PaletteChoice,
  selected: bool,
  on_click: impl Fn(&mut Window, &mut App) + 'static,
  cx: &App,
) -> AnyElement {
  let c = colors(cx);
  v_flex()
    .id(id)
    .test_support()
    .keyboard_stop(cx)
    .aria_label(name.clone())
    .flex_1()
    .min_w_0()
    .gap_3()
    .px_4()
    .py_3()
    .rounded_md()
    .border_2()
    .border_color(if selected { c.accent } else { c.border })
    .bg(c.surface)
    .cursor_pointer()
    .child(h_flex().gap_4().justify_center().child(theme_ball(family, false, selected, cx)).child(theme_ball(family, true, selected, cx)))
    .child(Label::new(name).font_weight(FontWeight::MEDIUM))
    .on_click(move |_, window, cx| on_click(window, cx))
    .into_any_element()
}

/// A heading of the page with, at its right, what belongs to the whole section.
fn heading(title: &'static str, actions: Option<AnyElement>) -> Div {
  h_flex().items_center().justify_between().child(super::section_title(title)).children(actions)
}

impl SettingsWindow {
  /// Build the theme and font settings.
  pub(super) fn appearance(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);

    // The color scheme: the light and the dark window side by side, and "System" as half of each.
    let (light, dark) = (crate::theme::palette(preferences.palette, false, None), crate::theme::palette(preferences.palette, true, None));
    let system = div()
      .absolute()
      .inset_0()
      .child(
        div()
          .absolute()
          .left_0()
          .top_0()
          .bottom_0()
          .w(relative(0.5))
          .overflow_hidden()
          .child(div().absolute().left_0().top_0().bottom_0().w(relative(2.)).child(window_picture(&light))),
      )
      .child(
        div()
          .absolute()
          .right_0()
          .top_0()
          .bottom_0()
          .w(relative(0.5))
          .overflow_hidden()
          .child(div().absolute().right_0().top_0().bottom_0().w(relative(2.)).child(window_picture(&dark))),
      );
    let scheme_card_for = |id: &'static str, label: &'static str, choice: ThemeChoice, picture: Div| {
      let store = self.store.clone();
      scheme_card(id, label, preferences.theme == choice, picture, move |_, cx| store.update(cx, |preferences| preferences.theme = choice), cx)
    };
    let scheme = h_flex()
      .gap_3()
      .items_stretch()
      .child(scheme_card_for("scheme-system", tr("commonSystem"), ThemeChoice::System, system))
      .child(scheme_card_for("scheme-light", tr("appearanceLight"), ThemeChoice::Light, window_picture(&light)))
      .child(scheme_card_for("scheme-dark", tr("appearanceDark"), ThemeChoice::Dark, window_picture(&dark)));

    // The themes: one card each, the chosen one ringed.
    let theme_card_for = |id: &'static str, name: SharedString, family: PaletteChoice| {
      let store = self.store.clone();
      theme_card(id, name, family, preferences.palette == family, move |_, cx| store.update(cx, |preferences| preferences.palette = family), cx)
    };
    let customize = Button::new("custom-colors")
      .label(tr("appearanceCustomizeColors"))
      .icon(Icon::empty().path("icons/paintbrush.svg"))
      .small()
      .outline()
      .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::EditThemeColors), cx));
    // Two rows of three, so that every card keeps room for its two balls and name.
    let themes = v_flex()
      .gap_3()
      .child(
        h_flex()
          .gap_3()
          .items_stretch()
          .child(theme_card_for("theme-own", ws_product::NAME.into(), PaletteChoice::Own))
          .child(theme_card_for("theme-github", "GitHub".into(), PaletteChoice::GitHub))
          .child(theme_card_for("theme-carbon", "Carbon".into(), PaletteChoice::Carbon)),
      )
      .child(
        h_flex()
          .gap_3()
          .items_stretch()
          .child(theme_card_for("theme-vercel", "Vercel".into(), PaletteChoice::Vercel))
          .child(theme_card_for("theme-azure-devops", "Azure DevOps".into(), PaletteChoice::AzureDevOps))
          .child(theme_card_for("theme-gitlab", "GitLab".into(), PaletteChoice::GitLab)),
      );

    // The window: how much of the desktop shows through it, and whether bright things behind it are dimmed.
    let auto_dim = self.store.0.read(cx).preferences.window_auto_dim;
    let store = self.store.clone();
    let dim_switch = Switch::new("window-auto-dim")
      .accessibility_label(tr("appearanceAutoDim"))
      .checked(auto_dim)
      .on_click(move |value, _, cx| store.update(cx, |preferences| preferences.window_auto_dim = *value));
    let mut window_rows = vec![row("icons/blend.svg", tr("commonWindowOpacity"), tr("appearanceLowerLets"), self.opacity_control(cx), cx)];
    // The dimming is a material of macOS; other systems have nothing for the switch to turn on.
    if cfg!(target_os = "macos") {
      window_rows.push(row("icons/sun.svg", tr("appearanceAutoDim"), tr("appearanceAutoDimHint"), dim_switch, cx));
    }
    let interface = card(&palette, window_rows);

    // The typography: each font with its size, and a preview under it.
    let sample = div()
      .mx_4()
      .mb_3()
      .px_3()
      .py_2()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .bg(palette.background)
      .child(Label::new(tr("appearanceAskAnything")));
    let fonts = card(
      &palette,
      vec![
        v_flex().child(row("icons/type.svg", tr("appearanceInterfaceFont"), tr("appearanceMenusLists"), self.font_picker(cx), cx)).child(sample),
        v_flex()
          .child(row("icons/code.svg", tr("appearanceCodeFont"), tr("appearanceDiffsEditor"), self.code_font_picker(cx), cx))
          .child(row(
            "icons/a-large-small.svg",
            tr("appearanceCodeSize"),
            tr("appearanceSizeCode"),
            self.size_control("code-size", DEFAULT_CODE_FONT_SIZE, |preferences| &mut preferences.code_font_size, cx),
            cx,
          ))
          .child(self.font_preview(cx)),
        row(
          "icons/folder-tree.svg",
          tr("appearanceExplorerSize"),
          tr("appearanceSizeFile"),
          self.size_control("explorer-size", DEFAULT_EXPLORER_FONT_SIZE, |preferences| &mut preferences.explorer_font_size, cx),
          cx,
        ),
      ],
    );

    v_flex()
      .gap_8()
      .child(v_flex().gap_3().child(heading(tr("appearanceColorScheme"), None)).child(scheme))
      .child(v_flex().gap_3().child(heading(tr("appearanceThemes"), Some(customize.into_any_element()))).child(themes))
      .child(v_flex().gap_3().child(heading(tr("appearanceWindow"), None)).child(interface))
      .child(v_flex().gap_3().child(heading(tr("appearanceTypography"), None)).child(fonts))
  }
}
