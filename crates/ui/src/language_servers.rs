//! The language servers page of Settings: for each language, whether its server is installed, running and used, with the
//! command that installs it and a way to choose another program. Nothing is installed or downloaded from here.

use crate::{
  components::display_path,
  editor::problems::server_settings,
  settings::{SettingsModel, Store},
  theme::{colors, FONT_SIZE_SM},
  workspace::Workspace,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    switch::Switch,
    v_flex, Sizable as _,
  },
  *,
};
use std::{collections::HashMap, path::PathBuf};
use ws_language::{Adapter, ADAPTERS};

/// The programs found for the families, by family.
type Found = HashMap<&'static str, PathBuf>;

/// The content of the page.
pub(crate) struct LanguageServers {
  model: Entity<SettingsModel>,
  /// The window whose editors run the servers.
  workspace: Entity<Workspace>,
  /// The program each family would use; looked up off the interface thread.
  found: Option<Found>,
  _lookup: Task<()>,
  _observe: Subscription,
}

impl LanguageServers {
  /// Connect the page to the profile's choices and look for the installed programs.
  pub fn new(model: Entity<SettingsModel>, workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
    // A choice made here or in another window changes which programs are used.
    let observe = cx.observe(&model, |this, _, cx| this.look_up(cx));
    let mut this = Self { model, workspace, found: None, _lookup: Task::ready(()), _observe: observe };
    this.look_up(cx);
    this
  }

  /// Search the usual folders for each family's program without blocking the interface.
  fn look_up(&mut self, cx: &mut Context<Self>) {
    let settings = server_settings(&self.model.read(cx).preferences);
    let task = cx.background_executor().spawn(async move {
      ADAPTERS.iter().filter_map(|adapter| Some((adapter.family, ws_language::installed_program(adapter.family, &settings)?))).collect::<Found>()
    });
    self._lookup = cx.spawn(async move |this, cx| {
      let found = task.await;
      let _ = this.update(cx, |this, cx| {
        this.found = Some(found);
        cx.notify();
      });
    });
    cx.notify();
  }

  /// Ask for a program file and use it for the family's server.
  fn choose_program(&mut self, family: &'static str, cx: &mut Context<Self>) {
    let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
    let store = Store(self.model.clone());
    cx.spawn(async move |_, cx| {
      let Ok(Ok(Some(paths))) = picked.await else { return };
      let Some(path) = paths.into_iter().next() else { return };
      cx.update(|cx| {
        store.update(cx, |preferences| {
          preferences.language_server_programs.insert(family.to_owned(), path);
        });
      });
    })
    .detach();
  }

  /// One language: its state, the switch that turns it off and the actions on its program.
  fn row(&self, adapter: &'static Adapter, running: usize, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let preferences = &self.model.read(cx).preferences;
    let family = adapter.family;
    let enabled = !preferences.disabled_language_servers.iter().any(|name| name == family);
    let chosen = preferences.language_server_programs.get(family).cloned();
    let found = self.found.as_ref().map(|found| found.get(family).cloned());
    // The project's own TypeScript server and the bundled one are found per project, so their absence here says little.
    let state = match (&found, running) {
      (_, 1..) => format!("Running for {running} project folder{}.", if running == 1 { "" } else { "s" }),
      (None, _) => "Looking for the program…".to_owned(),
      (Some(Some(program)), _) => format!("Ready: {}", display_path(program)),
      (Some(None), _) if family == "typescript" => "No global server. A project's own or the bundled server is used when there is one.".to_owned(),
      (Some(None), _) => format!("Not found. Install it with: {}", adapter.install),
    };
    let broken = chosen.as_ref().filter(|path| !path.is_file()).map(|path| format!("The chosen program {} does not exist.", display_path(path)));
    let store = Store(self.model.clone());
    let reset = Store(self.model.clone());
    h_flex()
      .gap_6()
      .px_4()
      .py_3()
      .items_center()
      .justify_between()
      .child(
        v_flex()
          .gap_0p5()
          .flex_1()
          .min_w_0()
          .child(Label::new(adapter.label).font_weight(FontWeight::MEDIUM))
          .child(Label::new(state).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
          .children(broken.map(|text| crate::components::feedback(crate::components::Feedback::Error, text, cx))),
      )
      .child(
        h_flex()
          .flex_none()
          .gap_2()
          .items_center()
          .child(
            Button::new(SharedString::from(format!("server-copy-{family}")))
              .small()
              .ghost()
              .label("Copy install command")
              .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(adapter.install.to_owned()))),
          )
          .child(
            Button::new(SharedString::from(format!("server-choose-{family}")))
              .small()
              .label("Choose program…")
              .on_click(cx.listener(move |this, _, _, cx| this.choose_program(family, cx))),
          )
          .when(chosen.is_some(), |actions| {
            actions.child(Button::new(SharedString::from(format!("server-default-{family}"))).small().ghost().label("Use default").on_click(
              move |_, _, cx| {
                reset.update(cx, |preferences| {
                  preferences.language_server_programs.remove(family);
                })
              },
            ))
          })
          .child(Switch::new(SharedString::from(format!("server-enabled-{family}"))).checked(enabled).on_click(move |value, _, cx| {
            let on = *value;
            store.update(cx, |preferences| {
              preferences.disabled_language_servers.retain(|name| name != family);
              if !on {
                preferences.disabled_language_servers.push(family.to_owned());
              }
            })
          })),
      )
  }
}

impl Render for LanguageServers {
  /// The languages in one card, and a button that restarts the running servers.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let running = self.workspace.read(cx).running_language_servers(cx);
    let last = ADAPTERS.len() - 1;
    let rows: Vec<Div> = ADAPTERS
      .iter()
      .enumerate()
      .map(|(index, adapter)| {
        let count = running.iter().filter(|(_, family)| *family == adapter.family).count();
        self.row(adapter, count, cx).when(index < last, |row| row.border_b_1().border_color(palette.border))
      })
      .collect();
    let workspace = self.workspace.clone();
    v_flex().gap_3().child(v_flex().w_full().rounded_md().border_1().border_color(palette.border).overflow_hidden().children(rows)).child(
      h_flex().child(Button::new("restart-language-servers").small().label("Restart language servers").on_click(cx.listener(
        move |this, _, window, cx| {
          workspace.update(cx, |workspace, cx| workspace.restart_language_servers(window, cx));
          this.look_up(cx);
        },
      ))),
    )
  }
}
