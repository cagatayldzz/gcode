//! Extensions: optional features that are compiled into the app and switched on by the user from the Extensions view of the sidebar.
//! The extensions of this build and the choice of the user are one global shared by every window.

use crate::components::KeyboardStop as _;
use crate::strings::{tr, trf};
use crate::{
  components::soft_input,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  base::{SelectableText, TextSelection},
  component::{
    button::{Button, ButtonVariants as _},
    clipboard::Clipboard,
    empty::{Empty, EmptyHeader, EmptyTitle},
    h_flex,
    input::{InputEvent, InputState},
    label::Label,
    notification::Notification,
    v_flex, ActiveTheme as _, Icon, Sizable as _, WindowExt as _,
  },
  *,
};
use std::collections::HashSet;
use ws_extensions::{Enablement, Info, PanelSpec, Registry};

/// The extensions this build contains and which of them the user switched on, for every window.
#[derive(Default)]
pub(crate) struct ExtensionState {
  registry: Registry,
  enablement: Option<Enablement>,
}

impl Global for ExtensionState {}

impl ExtensionState {
  /// The choice of the user; read from the data folder the first time it is needed.
  fn enablement(&mut self) -> &mut Enablement {
    self.enablement.get_or_insert_with(Enablement::load)
  }
}

/// Makes `registry` the extensions of the app. The application calls it once at startup; without it no extension exists.
pub fn use_extensions(registry: Registry, cx: &mut App) {
  cx.set_global(ExtensionState { registry, enablement: Some(Enablement::load()) });
}

/// Makes sure the state exists, with no extensions when the application gave none.
pub(crate) fn init(cx: &mut App) {
  if cx.try_global::<ExtensionState>().is_none() {
    cx.set_global(ExtensionState::default());
  }
}

/// Runs `read` on the state; an app without extensions gives it an empty one.
fn with_state<T>(cx: &App, read: impl FnOnce(&Registry, &Enablement) -> T) -> T {
  match cx.try_global::<ExtensionState>() {
    Some(ExtensionState { registry, enablement: Some(enablement) }) => read(registry, enablement),
    _ => read(&Registry::default(), &Enablement::default()),
  }
}

/// The extensions that are running, by id.
pub(crate) fn active_ids(cx: &App) -> Vec<&'static str> {
  with_state(cx, |registry, enablement| {
    registry.all().iter().filter(|extension| enablement.is_active(extension.info())).map(|extension| extension.info().id).collect()
  })
}

/// Every extension of the build with the choice of the user.
pub(crate) fn all_entries(cx: &App) -> Vec<Entry> {
  with_state(cx, |registry, enablement| {
    registry
      .all()
      .iter()
      .map(|extension| {
        let info = *extension.info();
        Entry { info, enabled: enablement.is_switched_on(&info), restart_due: enablement.restart_due(&info) }
      })
      .collect()
  })
}

/// Keeps the user's choice for an extension and brings every window in line with it.
pub(crate) fn switch(id: &str, enabled: bool, cx: &mut App) -> Result<Info, String> {
  if !cx.has_global::<ExtensionState>() {
    return Err(tr("extensionsExtensionNot").to_string());
  }
  let result = cx.update_global::<ExtensionState, _>(|state, _| {
    let info = *state.registry.get(id).ok_or_else(|| tr("extensionsExtensionNot").to_string())?.info();
    state.enablement().set(&info, enabled).map(|()| info).map_err(|error| error.to_string())
  });
  cx.refresh_windows();
  result
}

/// Whether the extension `id` is running: switched on, and for one that needs a restart, switched on when the app started.
pub fn is_active(id: &str, cx: &App) -> bool {
  with_state(cx, |registry, enablement| registry.get(id).is_some_and(|extension| enablement.is_active(extension.info())))
}

/// The buttons the running extensions add to the activity bar, with the id of the extension each belongs to.
pub(crate) fn active_panels(cx: &App) -> Vec<(&'static str, PanelSpec)> {
  with_state(cx, |registry, enablement| {
    registry
      .all()
      .iter()
      .filter(|extension| enablement.is_active(extension.info()))
      .filter_map(|extension| extension.panel().map(|panel| (extension.info().id, panel)))
      .collect()
  })
}

/// Sent when an extension was switched on or off.
pub(crate) struct ExtensionsChanged;

/// Sent when another extension was chosen in the list, or its page was closed.
pub(crate) struct ExtensionSelected;

/// An extension as the list and its page show it.
#[derive(Clone)]
pub(crate) struct Entry {
  pub info: Info,
  /// What the user chose.
  pub enabled: bool,
  /// Whether the choice only takes effect after a restart.
  pub restart_due: bool,
}

/// The Extensions view: the extensions that are switched on, and the ones that are not.
pub(crate) struct ExtensionsPanel {
  search: Entity<InputState>,
  /// The scroll position of the list, which has a scrollbar strip of its own.
  list_scroll: ScrollHandle,
  /// The extension whose page shows in the main area.
  selected: Option<String>,
  /// The extensions the open project recommends in the `extensions.json` of its config folder; they are marked in the list and never switched on for the user.
  recommended: HashSet<String>,
  _search_subscription: Subscription,
}

impl EventEmitter<ExtensionsChanged> for ExtensionsPanel {}
impl EventEmitter<ExtensionSelected> for ExtensionsPanel {}

impl ExtensionsPanel {
  /// Initialize the extension sidebar.
  pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
    let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("extensionsSearchExtensions")));
    let subscription = cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify());
    Self { search, list_scroll: ScrollHandle::new(), selected: None, recommended: HashSet::new(), _search_subscription: subscription }
  }

  /// Sets the extensions the open project recommends.
  pub(crate) fn set_recommended(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
    let ids: HashSet<String> = ids.into_iter().collect();
    if self.recommended != ids {
      self.recommended = ids;
      cx.notify();
    }
  }

  /// Switches an extension on or off for every window. One that needs a restart says so and waits for it.
  pub(crate) fn set_enabled(&mut self, id: &str, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
    let result = switch(id, enabled, cx);
    match result {
      Ok(info) if info.restart => {
        let restart = if enabled { "Restart {} to switch {} on." } else { "Restart {} to switch {} off." };
        window.push_notification(Notification::info(trf(restart, &[&ws_product::NAME, &info.name])), cx);
      }
      Ok(_) => {}
      Err(error) => window.push_notification(crate::failure(error), cx),
    }
    cx.emit(ExtensionsChanged);
    cx.notify();
  }

  /// Starts the app again so that the extensions that wait for it take effect.
  pub(crate) fn restart(&mut self, cx: &mut Context<Self>) {
    cx.defer(crate::profiles::restart);
  }

  /// Every extension of the build, as the list shows it: the switched-on ones first, then the others.
  fn entries(&self, cx: &App) -> (Vec<Entry>, Vec<Entry>) {
    with_state(cx, |registry, enablement| {
      let all = registry.all().iter().map(|extension| {
        let info = *extension.info();
        Entry { info, enabled: enablement.is_switched_on(&info), restart_due: enablement.restart_due(&info) }
      });
      all.partition(|entry| entry.enabled && !entry.info.planned)
    })
  }

  /// The chosen extension, as it is now; `None` when nothing is chosen.
  pub(crate) fn selected_entry(&self, cx: &App) -> Option<Entry> {
    let id = self.selected.as_deref()?;
    let (on, off) = self.entries(cx);
    on.into_iter().chain(off).find(|entry| entry.info.id == id)
  }

  /// Determine whether the extension detail area has an active item.
  pub(crate) fn has_selection(&self) -> bool {
    self.selected.is_some()
  }

  /// Shows the page of an extension in the main area, or closes it with `None`.
  pub(crate) fn select(&mut self, id: Option<String>, cx: &mut Context<Self>) {
    if self.selected != id {
      self.selected = id;
      cx.emit(ExtensionSelected);
      cx.notify();
    }
  }

  /// One compact row: the icon, the name, a line of what it is, and who publishes it. Choosing it shows its page.
  fn row(&self, entry: &Entry, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let info = entry.info;
    let selected = self.selected.as_deref() == Some(info.id);
    let tint = |text: &'static str, color: Hsla| {
      div().flex_none().px_1p5().rounded_md().bg(color.opacity(0.14)).text_size(FONT_SIZE_SM).text_color(color).child(text)
    };
    let mark: Option<AnyElement> = if info.planned {
      Some(tint(tr("extensionsSoon"), palette.text_secondary).into_any_element())
    } else if entry.restart_due {
      Some(tint(tr("commonRestart"), cx.theme().warning).into_any_element())
    } else if !entry.enabled && (self.recommended.contains(info.id) || self.recommended.contains(info.formerly)) {
      Some(tint(tr("extensionsRecommended"), cx.theme().success).into_any_element())
    } else {
      None
    };
    let meta = [info.publisher, &format!("v{}", info.version)].iter().filter(|part| part.len() > 1).copied().collect::<Vec<_>>().join(" · ");
    h_flex()
      .id(SharedString::from(format!("extension-{}", info.id)))
      .keyboard_row(cx)
      .aria_label(tr(info.name))
      .gap_3()
      .px_3()
      .py_2()
      .items_center()
      .border_b_1()
      .border_color(crate::theme::row_divider(&palette))
      .cursor_pointer()
      .when(selected, |row| row.bg(palette.selected))
      .hover(|row| row.bg(if selected { palette.selected_hover } else { palette.hover }))
      .child(crate::components::icon_tile(SharedString::from(info.icon), None, &palette))
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .child(
            h_flex()
              .gap_2()
              .items_center()
              .child(Label::new(tr(info.name)).font_weight(FontWeight::SEMIBOLD).flex_1().min_w_0().truncate())
              .children(mark),
          )
          .child(Label::new(tr(info.description)).text_size(FONT_SIZE_SM).text_color(palette.text_secondary).truncate())
          .child(Label::new(meta).text_size(FONT_SIZE_SM).text_color(palette.text_secondary).truncate()),
      )
      .on_click(cx.listener(move |this, _, _, cx| this.select(Some(info.id.to_string()), cx)))
  }

  /// Build the heading of a group of rows.
  fn heading(&self, title: &'static str, count: usize, cx: &App) -> impl IntoElement {
    crate::components::section_heading(title, Some(count.to_string().into()), &colors(cx))
  }
}

impl Render for ExtensionsPanel {
  /// Render the extension list, with the switched-on extensions first.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let theme = cx.theme().clone();
    let query = self.search.read(cx).value().trim().to_lowercase();
    let matches = |entry: &Entry| {
      query.is_empty()
        || [entry.info.name, entry.info.description, entry.info.publisher, tr(entry.info.name), tr(entry.info.description)]
          .iter()
          .any(|text| text.to_lowercase().contains(&query))
    };
    let (on, off) = self.entries(cx);
    let enabled_rows: Vec<AnyElement> = on.iter().filter(|entry| matches(entry)).map(|entry| self.row(entry, cx).into_any_element()).collect();
    let available_rows: Vec<AnyElement> = off.iter().filter(|entry| matches(entry)).map(|entry| self.row(entry, cx).into_any_element()).collect();
    let nothing = |text: &'static str| Label::new(text).px_3().py_2().text_color(theme.muted_foreground);
    let overflows = self.list_scroll.max_offset().y > px(0.);
    v_flex()
      .size_full()
      // The tab above names the view: the list starts with the search field.
      .child(div().flex_none().px_3().pt_3().pb_3().child(soft_input(&self.search, cx).prefix(Icon::empty().path("icons/search.svg").size_4())))
      // The scrollbar has a strip of its own beside the list, as in History, shown only while the rows are taller than the list.
      .child(
        h_flex()
          .flex_1()
          .min_h_0()
          .bg(crate::theme::surface(palette.background, cx))
          .child(
            div().flex_1().min_w_0().h_full().child(
              v_flex()
                .id("extensions-list")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.list_scroll)
                .child(self.heading(tr("commonEnabled"), enabled_rows.len(), cx))
                .when(enabled_rows.is_empty(), |list| {
                  list.child(nothing(if query.is_empty() { tr("extensionsNoExtensions") } else { tr("extensionsNoMatching") }))
                })
                .children(enabled_rows)
                .child(self.heading(tr("commonAvailable"), available_rows.len(), cx))
                .when(available_rows.is_empty(), |list| {
                  list.child(nothing(if query.is_empty() { tr("extensionsEveryExtension") } else { tr("extensionsNoMatching") }))
                })
                .children(available_rows),
            ),
          )
          .when(overflows, |row| row.child(crate::components::scrollbar_strip(&self.list_scroll, "extensions-scrollbar", cx))),
      )
  }
}

/// The width of the column of facts beside an extension's page.
const PAGE_FACTS_WIDTH: Pixels = px(260.);

/// The page of the chosen extension, in the main area: who it is from, what it does, and the buttons to switch it on or off and, when
/// a restart is due, to restart.
pub(crate) struct ExtensionPage {
  panel: Entity<ExtensionsPanel>,
  /// Routes the copy shortcut to the details when the user clicks their text.
  focus: FocusHandle,
  _observer: Subscription,
}

impl ExtensionPage {
  /// Observe the sidebar selection so the main detail region updates with it.
  pub fn new(panel: Entity<ExtensionsPanel>, cx: &mut Context<Self>) -> Self {
    let observer = cx.observe(&panel, |_, _, cx| cx.notify());
    Self { panel, focus: cx.focus_handle(), _observer: observer }
  }

  /// Render plain details with stable selection identity underneath the selected extension.
  fn detail(id: impl Into<ElementId>, text: impl Into<SharedString>) -> impl IntoElement + Styled {
    let text = text.into();
    div()
      .id(id)
      .test_support()
      .role(gpui_kit::accesskit::Role::Label)
      .aria_value(text.clone())
      .line_height(rems(1.25))
      .min_w_0()
      .cursor(CursorStyle::IBeam)
      .child(SelectableText::new("text", text))
  }

  /// A selectable heading for a section of the page.
  fn heading(text: &'static str) -> impl IntoElement {
    Self::detail(text, text).text_lg().font_weight(FontWeight::SEMIBOLD)
  }

  /// A row of the facts column: a name and its value, striped like a table. A copyable value has a copy button at the end.
  fn fact(name: &'static str, value: String, copyable: bool, striped: bool, cx: &App) -> impl IntoElement {
    let palette = colors(cx);
    let copy = copyable.then(|| {
      Clipboard::new(SharedString::from(format!("copy-extension-{name}")))
        .value(value.clone())
        .tooltip(trf("extensionsCopyThe", &[&name.to_lowercase()]))
    });
    h_flex()
      .gap_3()
      .px_2()
      .py_1()
      .when(striped, |row| row.bg(palette.surface))
      .id(name)
      .child(Self::detail("name", name).w_20().flex_none().text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
      .items_center()
      .child(Self::detail("value", value).flex_1().text_size(FONT_SIZE_SM))
      .children(copy)
  }
}

impl Render for ExtensionPage {
  /// Present the selected extension and its controls.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let theme = cx.theme().clone();
    let Some(entry) = self.panel.read(cx).selected_entry(cx) else {
      return Empty::new().size_full().child(EmptyHeader::new().title(EmptyTitle::new().child(tr("commonExtensionNot")))).into_any_element();
    };
    let info = entry.info;
    let button = |label: &'static str, primary: bool| {
      let button = Button::new(SharedString::from(format!("page-{label}-{}", info.id))).small().label(label);
      if primary {
        button.primary()
      } else {
        button.outline()
      }
    };
    let id = info.id;
    let actions: AnyElement = if info.planned {
      Label::new(tr("extensionsComingSoon")).text_color(palette.text_secondary).into_any_element()
    } else {
      let enabled = entry.enabled;
      h_flex()
        .gap_2()
        .items_center()
        .child(button(if enabled { tr("commonDisable") } else { tr("commonEnable") }, !enabled && !entry.restart_due).on_click(cx.listener(
          move |this, _, window, cx| {
            this.panel.update(cx, |panel, cx| panel.set_enabled(id, !enabled, window, cx));
          },
        )))
        .when(entry.restart_due, |row| {
          row.child(button(tr("commonRestart"), true).on_click(cx.listener(|this, _, _, cx| this.panel.update(cx, |panel, cx| panel.restart(cx)))))
        })
        .into_any_element()
    };
    let status = match (info.planned, entry.enabled, entry.restart_due) {
      (true, ..) => tr("extensionsDevelopment"),
      (_, true, true) => tr("extensionsAfterRestart"),
      (_, false, true) => tr("extensionsOffAfter"),
      (_, true, false) => tr("extensionsOn"),
      (_, false, false) => tr("commonOff"),
    };
    let facts = [
      (tr("extensionsIdentifier"), info.id.to_string(), true),
      (tr("commonVersion"), format!("v{}", info.version), false),
      (tr("extensionsPublisher"), info.publisher.to_string(), false),
      (tr("commonStatus"), status.to_string(), false),
      (tr("extensionsApplies"), if info.restart { tr("extensionsAfterARestart") } else { tr("extensionsAtOnce") }.to_string(), false),
    ];
    // Key the detail tree by extension so switching entries cannot reuse its text selection.
    v_flex()
      .id(SharedString::from(format!("extension-page-{id}")))
      .track_focus(&self.focus)
      .key_context("ExtensionPage")
      .on_action(|_: &crate::CopySelection, window, cx| {
        // Use the selection layer's painted ranges so the clipboard matches what the user highlighted.
        let text = TextSelection::selected_text(window, cx);
        if !text.is_empty() {
          cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
      })
      .size_full()
      .bg(crate::theme::surface(palette.background, cx))
      .child(
        h_flex()
          .gap_4()
          .p_6()
          .items_start()
          .border_b_1()
          .border_color(palette.border)
          .child(
            div()
              .flex_none()
              .size_20()
              .rounded_md()
              .border_1()
              .border_color(palette.border)
              .bg(palette.surface_alt)
              .flex()
              .items_center()
              .justify_center()
              .child(Icon::empty().path(SharedString::from(info.icon)).size_10().text_color(palette.text)),
          )
          .child(
            v_flex()
              .flex_1()
              .min_w_0()
              .gap_1p5()
              .child(Self::detail("title", tr(info.name)).text_2xl().font_weight(FontWeight::SEMIBOLD))
              .child(Self::detail("publisher-version", format!("{} · v{}", info.publisher, info.version)).text_color(palette.text_secondary))
              .child(Self::detail("summary", tr(info.description)))
              .when(entry.restart_due, |column| {
                column.child(Self::detail("restart-note", trf("extensionsRestartApply", &[&ws_product::NAME])).text_color(theme.warning))
              })
              // Keep the buttons at their natural width, like the other action groups.
              .child(h_flex().items_center().pt_1().child(actions)),
          )
          .child(
            Button::new("extension-page-close")
              .ghost()
              .small()
              .icon(Icon::empty().path("icons/x.svg"))
              .tooltip(tr("commonClose"))
              .on_click(cx.listener(|this, _, _, cx| this.panel.update(cx, |panel, cx| panel.select(None, cx)))),
          ),
      )
      .child(
        h_flex()
          .id("extension-page-body")
          .flex_1()
          .min_h_0()
          .overflow_y_scroll()
          .items_start()
          // When the page is narrow the facts move under the text instead of squeezing it.
          .flex_wrap()
          .gap_8()
          .p_6()
          .child(
            v_flex()
              .flex_1()
              .min_w(rems(20.))
              .gap_3()
              .child(Self::heading(tr("commonAbout")))
              .child(Self::detail("description", tr(info.description)))
              .when(!info.contributes.is_empty(), |column| {
                column
                  .child(Self::heading(tr("extensionsContributes")))
                  .child(Self::detail("places", info.contributes.iter().map(|place| tr(place)).collect::<Vec<_>>().join("\n")))
              }),
          )
          .child(
            v_flex().w(PAGE_FACTS_WIDTH).flex_none().gap_2().child(Self::heading(tr("extensionsDetails"))).child(
              v_flex().rounded_md().border_1().border_color(theme.border).overflow_hidden().children(
                facts.into_iter().enumerate().map(|(index, (name, value, copyable))| Self::fact(name, value, copyable, index % 2 == 0, cx)),
              ),
            ),
          ),
      )
      .into_any_element()
  }
}
