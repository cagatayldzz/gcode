//! The Privacy, Advanced, Computer use and AppSnap pages.

use super::look::{badge, empty, tile, Mark, Tint};
use super::{card, plain_row, row, section, Page, SettingsWindow};
use crate::strings::{tr, trf};
use crate::theme::{colors, FONT_SIZE_SM};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    v_flex, Sizable as _,
  },
  *,
};

/// The panes of System Settings that controlling the desktop and picturing windows need, with the mark and button id of each.
const PERMISSIONS: [(Mark, &str, &str, &str); 2] = [
  (
    ("icons/accessibility.svg", Tint::Blue),
    "open-accessibility",
    "systemAccessibility",
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
  ),
  (
    ("icons/screen-share.svg", Tint::Red),
    "open-screen-recording",
    "systemScreenRecording",
    "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
  ),
];

impl SettingsWindow {
  /// A button that goes to another page of Settings.
  fn page_link(&self, id: &'static str, page: Page, cx: &mut Context<Self>) -> Button {
    Button::new(id).small().outline().label(tr("commonOpen")).on_click(cx.listener(move |this, _, _, cx| this.select(page, cx)))
  }

  /// The rows that open the system's permission panes.
  fn permission_rows(&self, panes: &[(Mark, &'static str, &'static str, &'static str)], cx: &App) -> Vec<Div> {
    panes
      .iter()
      .map(|&(mark, id, title, address)| {
        let button = Button::new(id).small().outline().label(tr("systemOpenSettings")).on_click(move |_, _, cx| cx.open_url(address));
        plain_row(mark, tr(title), button, cx)
      })
      .collect()
  }

  /// Build the page about controlling the desktop. Assistants cannot do it yet, and the page says so.
  pub(super) fn computer_use(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let state = h_flex()
      .gap_3()
      .p_4()
      .items_center()
      .child(tile("icons/monitor.svg", Tint::Orange, cx))
      .child(div().flex_1().min_w_0().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(tr("computerNotYet")))
      .child(badge(tr("computerNotAvailable"), Tint::Orange, cx));
    v_flex()
      .gap_8()
      .child(card(&palette, vec![state]))
      .child(section(tr("systemPermissions"), card(&palette, self.permission_rows(&PERMISSIONS, cx))))
  }

  /// Build the page that pictures a window of another application for a conversation.
  pub(super) fn app_snap(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let workspace = self.workspace.clone();
    let capture = Button::new("capture-window")
      .small()
      .primary()
      .label(tr("appSnapCapture"))
      .on_click(move |_, window, cx| workspace.update(cx, |workspace, cx| workspace.capture_window(window, cx)));
    v_flex()
      .gap_8()
      .child(card(&palette, vec![row(("icons/camera.svg", Tint::Purple), tr("appSnapWindow"), tr("appSnapHint"), capture, cx)]))
      .child(section(tr("systemPermissions"), card(&palette, self.permission_rows(&PERMISSIONS[1..], cx))))
  }

  /// Build the page about what leaves the computer and what assistants inherit.
  pub(super) fn privacy(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let network = card(
      &palette,
      vec![
        plain_row(("icons/eye-off.svg", Tint::Green), tr("privacyAnalytics"), badge(tr("privacyNoneCollected"), Tint::Green, cx), cx),
        self.switch_row(
          ("icons/refresh-cw.svg", Tint::Blue),
          "privacy-check-updates",
          tr("settingsCheckUpdates"),
          tr("privacyUpdatesHint"),
          preferences.check_updates,
          |preferences, value| preferences.check_updates = value,
          cx,
        ),
      ],
    );
    let inherited = preferences.agent_environment.iter().map(|name| {
      let (store, removed) = (self.store.clone(), name.clone());
      let button =
        Button::new(SharedString::from(format!("environment-remove-{name}"))).small().ghost().label(tr("commonRemove")).on_click(move |_, _, cx| {
          let removed = removed.clone();
          store.update(cx, |preferences| preferences.agent_environment.retain(|name| *name != removed))
        });
      h_flex()
        .gap_3()
        .px_4()
        .py_2()
        .items_center()
        .child(tile("icons/braces.svg", Tint::Cyan, cx))
        .child(div().flex_1().min_w_0().child(Label::new(name.clone())))
        .child(button)
    });
    let mut environment: Vec<Div> = inherited.collect();
    if environment.is_empty() {
      environment.push(div().child(empty(("icons/braces.svg", Tint::Cyan), tr("privacyNoVariables"), cx)));
    }
    let access = card(
      &palette,
      vec![
        row(
          ("icons/shield-check.svg", Tint::Green),
          tr("privacyTrust"),
          tr("settingsProjectsTrust"),
          self.page_link("privacy-trust", Page::Trust, cx),
          cx,
        ),
        row(
          ("icons/lock-keyhole.svg", Tint::Orange),
          tr("commonSecrets"),
          tr("settingsPasswordsKeys"),
          self.page_link("privacy-secrets", Page::Secrets, cx),
          cx,
        ),
      ],
    );
    v_flex()
      .gap_8()
      .child(section(tr("privacyNetwork"), network))
      .child(section(tr("privacyInherited"), card(&palette, environment)))
      .child(section(tr("privacyAccess"), access))
  }

  /// Build the page of the choices that are rarely needed.
  pub(super) fn advanced(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    let behavior = card(
      &palette,
      vec![self.switch_row(
        ("icons/log-out.svg", Tint::Red),
        "confirm-quit",
        tr("advancedConfirmQuit"),
        tr("advancedConfirmQuitHint"),
        preferences.confirm_quit,
        |preferences, value| preferences.confirm_quit = value,
        cx,
      )],
    );
    let data = ws_storage::data_dir();
    let folder = data.clone();
    let tools = card(
      &palette,
      vec![
        row(
          ("icons/folder.svg", Tint::Yellow),
          tr("settingsDataFolder"),
          trf("advancedDataHint", &[&crate::components::display_path(&data)]),
          Button::new("advanced-data").small().outline().label(tr("commonRevealInFinder")).on_click(move |_, _, cx| cx.reveal_path(&folder)),
          cx,
        ),
        row(
          ("icons/sparkles.svg", Tint::Purple),
          tr("advancedWelcome"),
          tr("advancedWelcomeHint"),
          Button::new("advanced-welcome")
            .small()
            .outline()
            .label(tr("commonOpen"))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::ShowWelcome), cx)),
          cx,
        ),
      ],
    );
    v_flex().gap_8().child(section(tr("advancedBehavior"), behavior)).child(section(tr("advancedTools"), tools))
  }
}
