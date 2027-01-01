//! The cards of the Privacy, Computer use and AppSnap pages, and those of the General page about quitting and the app's own files.

use super::look::{badge, empty, tile, Mark};
use super::{card, plain_row, row, Page, SettingsWindow};
use crate::strings::{tr, trf};
use crate::theme::{colors, FONT_SIZE_SM};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    Sizable as _,
  },
  *,
};

/// The panes of System Settings that controlling the desktop and picturing windows need, with the mark and button id of each.
const PERMISSIONS: [(Mark, &str, &str, &str); 2] = [
  (
    "icons/accessibility.svg",
    "open-accessibility",
    "systemAccessibility",
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
  ),
  (
    "icons/screen-share.svg",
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

  /// What controlling the desktop can do today. Assistants cannot do it yet, and the card says so.
  pub(super) fn computer_state_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let state = h_flex()
      .gap_3()
      .p_4()
      .items_center()
      .child(tile("icons/monitor.svg", cx))
      .child(div().flex_1().min_w_0().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(tr("computerNotYet")))
      .child(badge(tr("computerNotAvailable"), cx));
    card(&palette, vec![state])
  }

  /// The system permissions controlling the desktop needs.
  pub(super) fn computer_permissions_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    card(&palette, self.permission_rows(&PERMISSIONS, cx))
  }

  /// The button that pictures a window of another application for a conversation.
  pub(super) fn app_snap_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let workspace = self.workspace.clone();
    let capture = Button::new("capture-window")
      .small()
      .primary()
      .label(tr("appSnapCapture"))
      .on_click(move |_, window, cx| workspace.update(cx, |workspace, cx| workspace.capture_window(window, cx)));
    card(&palette, vec![row("icons/camera.svg", tr("appSnapWindow"), tr("appSnapHint"), capture, cx)])
  }

  /// The system permission picturing a window needs.
  pub(super) fn app_snap_permissions_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    card(&palette, self.permission_rows(&PERMISSIONS[1..], cx))
  }

  /// What leaves the computer.
  pub(super) fn network_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    card(
      &palette,
      vec![
        plain_row("icons/eye-off.svg", tr("privacyAnalytics"), badge(tr("privacyNoneCollected"), cx), cx),
        self.switch_row(
          "icons/refresh-cw.svg",
          "privacy-check-updates",
          tr("settingsCheckUpdates"),
          tr("privacyUpdatesHint"),
          preferences.check_updates,
          |preferences, value| preferences.check_updates = value,
          cx,
        ),
        self.switch_row(
          "icons/gauge.svg",
          "privacy-check-usage",
          tr("privacyCheckUsage"),
          tr("privacyUsageHint"),
          preferences.check_usage,
          |preferences, value| preferences.check_usage = value,
          cx,
        ),
      ],
    )
  }

  /// The environment variables assistants inherit.
  pub(super) fn inherited_card(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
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
        .child(tile("icons/braces.svg", cx))
        .child(div().flex_1().min_w_0().child(Label::new(name.clone())))
        .child(button)
    });
    let mut environment: Vec<Div> = inherited.collect();
    if environment.is_empty() {
      environment.push(div().child(empty("icons/braces.svg", tr("privacyNoVariables"), cx)));
    }
    card(&palette, environment)
  }

  /// The ways to the pages that say what projects and programs may reach.
  pub(super) fn access_card(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    card(
      &palette,
      vec![
        row("icons/shield-check.svg", tr("privacyTrust"), tr("settingsProjectsTrust"), self.page_link("privacy-trust", Page::Trust, cx), cx),
        row("icons/lock-keyhole.svg", tr("commonSecrets"), tr("settingsPasswordsKeys"), self.page_link("privacy-secrets", Page::Secrets, cx), cx),
      ],
    )
  }

  /// The choice about leaving the app, shown on the General page.
  pub(super) fn behavior_card(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let preferences = self.store.preferences(cx);
    card(
      &palette,
      vec![self.switch_row(
        "icons/log-out.svg",
        "confirm-quit",
        tr("advancedConfirmQuit"),
        tr("advancedConfirmQuitHint"),
        preferences.confirm_quit,
        |preferences, value| preferences.confirm_quit = value,
        cx,
      )],
    )
  }

  /// The data folder and the welcome screen, shown on the General page.
  pub(super) fn tools_card(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let data = ws_storage::data_dir();
    let folder = data.clone();
    card(
      &palette,
      vec![
        row(
          "icons/folder.svg",
          tr("settingsDataFolder"),
          trf("advancedDataHint", &[&crate::components::display_path(&data)]),
          Button::new("advanced-data").small().outline().label(tr("commonRevealInFinder")).on_click(move |_, _, cx| cx.reveal_path(&folder)),
          cx,
        ),
        row(
          "icons/sparkles.svg",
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
    )
  }
}
