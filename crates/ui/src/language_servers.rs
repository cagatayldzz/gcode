//! The language servers page of Settings: for each language, whether its server is installed, running and used, with the
//! command that installs it and a way to choose another program. A missing server is installed only after the user agrees in a dialog.

use crate::strings::{tr, trf};
use crate::{
  components::display_path,
  components::{icon_tile, CenteredModal as _},
  editor::problems::server_settings,
  language_server_install::InstallServer,
  settings::{SettingsModel, Store},
  settings_window::card,
  task_dialog::TaskDialog,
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
    v_flex, ActiveTheme as _, Icon, Sizable as _, WindowExt as _,
  },
  *,
};
use std::{
  collections::{HashMap, HashSet},
  path::PathBuf,
  sync::Arc,
};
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
  /// Chosen programs that are not on the disk, found by the same lookup.
  missing: HashSet<PathBuf>,
  _lookup: Task<()>,
  _observe: Subscription,
}

impl LanguageServers {
  /// Connect the page to the profile's choices and look for the installed programs.
  pub fn new(model: Entity<SettingsModel>, workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
    // A choice made here or in another window changes which programs are used.
    let observe = cx.observe(&model, |this, _, cx| this.look_up(cx));
    let mut this = Self { model, workspace, found: None, missing: HashSet::new(), _lookup: Task::ready(()), _observe: observe };
    this.look_up(cx);
    this
  }

  /// Search the usual folders for each family's program without blocking the interface.
  fn look_up(&mut self, cx: &mut Context<Self>) {
    let settings = server_settings(&self.model.read(cx).preferences);
    let task = cx.background_executor().spawn(async move {
      let found =
        ADAPTERS.iter().filter_map(|adapter| Some((adapter.family, ws_language::installed_program(adapter.family, &settings)?))).collect::<Found>();
      let missing = settings.programs.into_values().filter(|path| !path.is_file()).collect::<HashSet<_>>();
      (found, missing)
    });
    self._lookup = cx.spawn(async move |this, cx| {
      let (found, missing) = task.await;
      let _ = this.update(cx, |this, cx| {
        this.found = Some(found);
        this.missing = missing;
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

  /// Open the dialog that installs a family's server, and look again when it is over.
  fn install(&mut self, adapter: &'static Adapter, window: &mut Window, cx: &mut Context<Self>) {
    // Only shells that understand the way the command is passed on are used.
    let shell = std::env::var("SHELL")
      .ok()
      .filter(|shell| ["/zsh", "/bash", "/sh", "/ksh"].iter().any(|name| shell.ends_with(name)))
      .unwrap_or_else(|| "/bin/sh".into());
    let task: Arc<dyn ws_extensions::Task> = Arc::new(InstallServer::new(adapter, shell));
    let page = cx.weak_entity();
    let handle = window.window_handle();
    let dialog = cx.new(|_| {
      TaskDialog::new(task.clone(), move |cx| {
        let _ = handle.update(cx, |_, window, cx| {
          let _ = page.update(cx, |this, cx| {
            // A server that was already switched on starts for the open files now that it is there.
            let enabled = this.model.read(cx).preferences.enabled_language_servers.iter().any(|name| name == adapter.family);
            if enabled {
              this.workspace.clone().update(cx, |workspace, cx| workspace.restart_language_servers(window, cx));
            }
            this.look_up(cx);
          });
        });
      })
    });
    window.open_dialog(cx, move |surface, _, _| {
      surface.centered_modal().title(task.title()).close_button(false).overlay_closable(false).keyboard(false).child(dialog.clone())
    });
  }

  /// One language: its state, the switch that turns it off and the actions on its program.
  fn row(&self, adapter: &'static Adapter, running: usize, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let preferences = &self.model.read(cx).preferences;
    let family = adapter.family;
    let enabled = preferences.enabled_language_servers.iter().any(|name| name == family);
    let chosen = preferences.language_server_programs.get(family).cloned();
    let found = self.found.as_ref().map(|found| found.get(family).cloned());
    // The project's own TypeScript server and the bundled one are found per project, so their absence here says little.
    let state = match (&found, running) {
      (_, 1..) => trf("lspRunningRunning", &[&running, &(if running == 1 { "" } else { "s" })]),
      (None, _) => tr("lspLookingProgram").to_owned(),
      (Some(Some(program)), _) => trf("languageServersReady", &[&display_path(program)]),
      (Some(None), _) if family == "typescript" => tr("lspNoGlobalServer").to_owned(),
      (Some(None), _) => trf("lspNotFoundInstall", &[&adapter.install]),
    };
    let broken = chosen.as_ref().filter(|path| self.missing.contains(*path)).map(|path| trf("lspChosenProgramNot", &[&display_path(path)]));
    let store = Store(self.model.clone());
    let reset = Store(self.model.clone());
    h_flex()
      .gap_3()
      .px_4()
      .py_3()
      .items_center()
      // Green while it is on and found, gray otherwise.
      .child(icon_tile(
        "icons/code.svg",
        Some(if enabled && matches!(found, Some(Some(_))) { cx.theme().success } else { palette.text_secondary }),
        &palette,
      ))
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
          // Only a program that was not found needs its install command.
          .when(matches!(found, Some(None)), |actions| {
            actions.child(
              Button::new(SharedString::from(format!("server-copy-{family}")))
                .small()
                .ghost()
                .icon(Icon::empty().path("icons/copy.svg"))
                .tooltip(tr("lspCopyInstallCommand"))
                .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(adapter.install.to_owned()))),
            )
          })
          .when(matches!(found, Some(None)), |actions| {
            actions.child(
              Button::new(SharedString::from(format!("server-install-{family}")))
                .small()
                .outline()
                .label(tr("commonInstall"))
                .on_click(cx.listener(move |this, _, window, cx| this.install(adapter, window, cx))),
            )
          })
          .child(
            Button::new(SharedString::from(format!("server-choose-{family}")))
              .small()
              .ghost()
              .icon(Icon::empty().path("icons/folder-open.svg"))
              .tooltip(tr("lspChooseProgram"))
              .on_click(cx.listener(move |this, _, _, cx| this.choose_program(family, cx))),
          )
          .when(chosen.is_some(), |actions| {
            actions.child(Button::new(SharedString::from(format!("server-default-{family}"))).small().ghost().label(tr("lspUseDefault")).on_click(
              move |_, _, cx| {
                reset.update(cx, |preferences| {
                  preferences.language_server_programs.remove(family);
                })
              },
            ))
          })
          .child(
            Switch::new(SharedString::from(format!("server-enabled-{family}")))
              .accessibility_label(trf("lspEnableFamily", &[&family]))
              .checked(enabled)
              .on_click(move |value, _, cx| {
                let on = *value;
                store.update(cx, |preferences| {
                  preferences.enabled_language_servers.retain(|name| name != family);
                  if on {
                    preferences.enabled_language_servers.push(family.to_owned());
                  }
                })
              }),
          ),
      )
  }
}

impl Render for LanguageServers {
  /// The languages in one card, and a button that restarts the running servers.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let running = self.workspace.read(cx).running_language_servers(cx);
    let rows: Vec<Div> = ADAPTERS
      .iter()
      .map(|adapter| {
        let count = running.iter().filter(|(_, family)| *family == adapter.family).count();
        self.row(adapter, count, cx)
      })
      .collect();
    let workspace = self.workspace.clone();
    v_flex().gap_3().child(card(&palette, rows)).child(
      h_flex().child(
        Button::new("restart-language-servers")
          .small()
          .outline()
          .icon(Icon::empty().path("icons/refresh-cw.svg"))
          .label(tr("lspRestartLanguage"))
          .on_click(cx.listener(move |this, _, window, cx| {
            workspace.update(cx, |workspace, cx| workspace.restart_language_servers(window, cx));
            this.look_up(cx);
          })),
      ),
    )
  }
}
