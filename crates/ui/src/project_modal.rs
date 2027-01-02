//! A project's settings, in a dialog with a tab each for the project itself, its assistants and its editor. Nothing but a tool
//! server's permission is kept until Save.

use crate::menu::MenuButton as _;
use crate::strings::{tr, trf};
use crate::{
  components::{avatar_look, choice_menu, display_path, icon_path, segmented, Segment, PROJECT_ICONS},
  project_setup::field,
  settings_window::{card, row, section},
  theme::{colors, FONT_SIZE_SM},
  workspace::{ListedServer, Workspace, INSTRUCTION_FILES},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    clipboard::Clipboard,
    h_flex,
    input::{Input, InputState},
    label::Label,
    menu::PopupMenuItem,
    switch::Switch,
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _,
  },
  *,
};
use std::rc::Rc;
use ws_storage::{Category, LineEndings, Project, ProjectEditorSettings};

/// The pages of the dialog, in the order of their tabs.
#[derive(Clone, Copy, PartialEq)]
enum Page {
  General,
  Assistants,
  Editor,
}

// What the tabs are made of.
impl Page {
  /// Every page, in the order of the tabs.
  const ALL: [Page; 3] = [Page::General, Page::Assistants, Page::Editor];

  /// The tab's name and mark.
  fn segment(self) -> Segment {
    match self {
      Page::General => Segment { label: tr("commonGeneral"), icon: "icons/settings.svg" },
      Page::Assistants => Segment { label: tr("projectModalAssistants"), icon: "icons/bot.svg" },
      Page::Editor => Segment { label: tr("commonEditor"), icon: "icons/code.svg" },
    }
  }
}

/// What the chips under the path say about the repository.
#[derive(Default)]
struct Standing {
  branch: Option<String>,
  changed: usize,
  remotes: usize,
}

/// What the dialog offers to choose from: the categories of the project list and the assistants that are switched on.
pub(crate) struct Choices {
  pub categories: Vec<Category>,
  /// Id and name.
  pub assistants: Vec<(String, String)>,
}

/// The dialog's state: the project as it was opened and as edited so far.
pub(crate) struct ProjectModal {
  saved: Project,
  draft: Project,
  name: Entity<InputState>,
  choices: Choices,
  /// The name of a category to create on Save; it wins over the one chosen in the menu.
  new_category: Entity<InputState>,
  standing: Standing,
  /// The tab that is showing.
  page: Page,
  /// The tool servers as they were when the dialog opened, with what was allowed since.
  servers: Vec<ListedServer>,
  workspace: WeakEntity<Workspace>,
  _observers: [Subscription; 2],
}

impl ProjectModal {
  /// Opens the dialog's content; the repository is read off the interface thread.
  pub fn new(
    project: Project,
    servers: Vec<ListedServer>,
    choices: Choices,
    workspace: WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let field = |value: String, hint: &'static str, window: &mut Window, cx: &mut Context<Self>| {
      cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(value))
    };
    let name = field(project.name(), tr("commonName"), window, cx);
    let new_category = field(String::new(), tr("commonNewCategory"), window, cx);
    let observers = [cx.observe(&name, |_, _, cx| cx.notify()), cx.observe(&new_category, |_, _, cx| cx.notify())];
    let root = project.path.clone();
    let work = cx.background_executor().spawn(async move {
      let summary = ws_git::summary(&root);
      Standing {
        branch: summary.as_ref().map(|summary| summary.branch.clone()),
        changed: summary.as_ref().map_or(0, |summary| summary.changed()),
        remotes: ws_git::remote_count(&root),
      }
    });
    cx.spawn(async move |this, cx| {
      let standing = work.await;
      let _ = this.update(cx, |this, cx| {
        this.standing = standing;
        cx.notify();
      });
    })
    .detach();
    let standing = Standing::default();
    let page = Page::General;
    Self { saved: project.clone(), draft: project, name, choices, new_category, standing, page, servers, workspace, _observers: observers }
  }

  /// The project as the fields have it now.
  fn edited(&self, cx: &App) -> Project {
    let mut project = self.draft.clone();
    let name = self.name.read(cx).value().trim().to_string();
    project.name = Some(name).filter(|name| !name.is_empty() && *name != project.folder_name());
    project
  }

  /// Puts the project back to what a newly added one has, including which assistants it offers.
  fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    (self.draft.icon, self.draft.color) = (None, None);
    self.draft.disabled_assistants.clear();
    self.draft.pinned = false;
    self.draft.editor = ProjectEditorSettings::default();
    let folder = self.draft.folder_name();
    self.name.update(cx, |input, cx| input.set_value(folder, window, cx));
    cx.notify();
  }

  /// Allows the server in this row, or takes that back, at once: it is a permission and not part of what Save keeps.
  fn toggle_server(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
    let Some(listed) = self.servers.get_mut(at) else { return };
    listed.approved = !listed.approved;
    let (server, approved, project) = (listed.server.clone(), listed.approved, self.saved.path.clone());
    let _ = self.workspace.update(cx, |workspace, cx| workspace.set_server_approved(&project, &server, approved, window, cx));
    cx.notify();
  }

  /// Closes the dialog and has the workspace open a file.
  fn leave_for(&mut self, window: &mut Window, cx: &mut Context<Self>, open: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>)) {
    window.close_dialog(cx);
    let _ = self.workspace.update(cx, |workspace, cx| open(workspace, window, cx));
  }

  /// The tool servers with their permissions, and the files that configure and instruct the assistants.
  fn render_assistant_files(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let mut rows: Vec<Div> = self
      .servers
      .iter()
      .enumerate()
      .map(|(at, listed)| {
        let origin = if listed.from_project { tr("projectModalProject") } else { tr("commonProfile") };
        let id = SharedString::from(format!("tool-server-{origin}-{}-{}", listed.server.name, listed.server.signature()));
        let allow = Button::new(id)
          .small()
          .label(if listed.approved { tr("projectModalAllowed") } else { tr("projectModalAllow") })
          .when(listed.approved, |button| button.primary())
          .on_click(cx.listener(move |this, _, window, cx| this.toggle_server(at, window, cx)));
        row(None, trf("projectModalOrigin", &[&listed.server.name, &origin]), listed.server.runs(), allow, cx)
      })
      .collect();
    let file = |id: &'static str, label: String| Button::new(id).outline().small().label(label);
    let instructions = INSTRUCTION_FILES.into_iter().map(|name| {
      file(name, trf("projectModalEditName", &[&name])).on_click(cx.listener(move |this, _, window, cx| {
        let project = this.saved.path.clone();
        this.leave_for(window, cx, |workspace, window, cx| workspace.edit_instructions(project, name, window, cx));
      }))
    });
    let servers = [("tool-servers-project", tr("projectModalEditProject"), false), ("tool-servers-profile", tr("projectModalEditProfile"), true)];
    let servers = servers.into_iter().map(|(id, label, profile)| {
      file(id, label.to_string()).on_click(cx.listener(move |this, _, window, cx| {
        let project = this.saved.path.clone();
        this.leave_for(window, cx, |workspace, window, cx| workspace.edit_servers(project, profile, window, cx));
      }))
    });
    // The buttons that open the configuration close the card, under the servers they configure.
    rows.push(h_flex().flex_wrap().gap_2().px_4().py_3().children(servers));
    v_flex()
      .gap_5()
      .child(section(
        tr("projectModalToolServers"),
        v_flex().gap_2().child(Label::new(tr("projectModalServerRuns")).px_1().text_size(FONT_SIZE_SM).text_color(muted)).child(card(&palette, rows)),
      ))
      .child(section(tr("projectModalInstructionsAssistants"), h_flex().flex_wrap().gap_2().children(instructions)))
  }

  /// Changes the draft from a menu or a switch.
  fn change(entity: &Entity<Self>, cx: &mut App, change: impl FnOnce(&mut Project)) {
    entity.update(cx, |this, cx| {
      change(&mut this.draft);
      cx.notify();
    })
  }

  /// Where the project stands: its category and whether it is kept at the top.
  fn render_placement(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let modal = cx.entity();
    let chosen = self.draft.category.clone();
    let categories = self.choices.categories.clone();
    let shown = categories
      .iter()
      .find(|category| Some(&category.id) == chosen.as_ref())
      .map_or(tr("commonNoCategory").to_owned(), |category| category.name.clone());
    let pick = Button::new("project-category").small().outline().label(shown).dropdown_caret(true).native_dropdown_menu(move |mut menu, _, _| {
      let options = std::iter::once((None, tr("commonNoCategory").to_owned()))
        .chain(categories.iter().map(|category| (Some(category.id.clone()), category.name.clone())));
      for (id, label) in options {
        let modal = modal.clone();
        menu = menu.item(
          PopupMenuItem::new(label).checked(chosen == id).on_click(move |_, _, cx| Self::change(&modal, cx, |project| project.category = id.clone())),
        );
      }
      menu
    });
    let pinned = cx.entity();
    let pin = Switch::new("project-pinned")
      .accessibility_label(tr("projectModalKeepTop"))
      .checked(self.draft.pinned)
      .on_click(move |value, _, cx| Self::change(&pinned, cx, |project| project.pinned = *value));
    let new_category = div().w_40().child(Input::new(&self.new_category).small());
    card(
      &palette,
      vec![
        row(None, tr("projectModalCategory"), "", pick, cx),
        row(None, tr("commonNewCategory"), tr("projectModalCreatedOnSave"), new_category, cx),
        row(None, tr("projectModalKeepTop"), "", pin, cx),
      ],
    )
  }

  /// A switch for every assistant: off keeps it from being offered in this project.
  fn render_assistants(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let modal = cx.entity();
    let rows = self
      .choices
      .assistants
      .iter()
      .map(|(id, name)| {
        let (modal, id) = (modal.clone(), id.clone());
        let switch = Switch::new(SharedString::from(format!("project-assistant-{id}")))
          .accessibility_label(name.clone())
          .checked(!self.draft.disabled_assistants.contains(&id))
          .on_click(move |value, _, cx| {
            let on = *value;
            Self::change(&modal, cx, |project| {
              project.disabled_assistants.retain(|off| off != &id);
              if !on {
                project.disabled_assistants.push(id.clone());
              }
            })
          });
        row(None, name.clone(), "", switch, cx)
      })
      .collect();
    card(&palette, rows)
  }

  /// How the editor treats the project's files when the project's own configuration files say nothing.
  fn render_editor(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let settings = self.draft.editor;
    let (tabs, endings, hard, format) = (cx.entity(), cx.entity(), cx.entity(), cx.entity());
    // The sizes on offer are 1 to 8, so a size stands one place before itself in the menu.
    let tab_size = choice_menu(
      "project-tab-size",
      (1..=8).map(|size: usize| SharedString::from(size.to_string())).collect(),
      settings.tab_size.saturating_sub(1),
      Rc::new(move |at, cx| Self::change(&tabs, cx, |project| project.editor.tab_size = at + 1)),
    );
    const ENDINGS: [LineEndings; 3] = [LineEndings::Preserve, LineEndings::Lf, LineEndings::Crlf];
    let line_endings = choice_menu(
      "project-line-endings",
      vec![tr("projectModalKeepFiles").into(), "LF".into(), "CRLF".into()],
      ENDINGS.iter().position(|ending| *ending == settings.line_endings).unwrap_or_default(),
      Rc::new(move |at, cx| Self::change(&endings, cx, |project| project.editor.line_endings = ENDINGS[at])),
    );
    let hard_tabs = Switch::new("project-hard-tabs")
      .accessibility_label(tr("projectModalIndentTabs"))
      .checked(settings.hard_tabs)
      .on_click(move |value, _, cx| Self::change(&hard, cx, |project| project.editor.hard_tabs = *value));
    let format_on_save = Switch::new("project-format-on-save")
      .accessibility_label(tr("projectModalFormatSave"))
      .checked(settings.format_on_save)
      .on_click(move |value, _, cx| Self::change(&format, cx, |project| project.editor.format_on_save = *value));
    card(
      &palette,
      vec![
        row(None, tr("projectModalTabSize"), "", tab_size, cx),
        row(None, tr("projectModalLineEndings"), "", line_endings, cx),
        row(None, tr("projectModalIndentTabs"), "", hard_tabs, cx),
        row(None, tr("projectModalFormatSave"), "", format_on_save, cx),
      ],
    )
  }

  /// The avatar, with the pencil on its corner that chooses its icon.
  fn render_avatar(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let look = avatar_look(&self.draft, false, cx);
    let modal = cx.entity();
    let current = self.draft.icon.clone();
    let pencil = Button::new("project-icon")
      .ghost()
      .xsmall()
      .icon(Icon::empty().path("icons/pencil.svg"))
      .tooltip(tr("projectModalChooseIcon"))
      .native_dropdown_menu(move |mut menu, _, _| {
        for (icon, label) in std::iter::once((None, tr("projectModalFirstLetter"))).chain(PROJECT_ICONS.iter().map(|icon| (Some(*icon), *icon))) {
          let (modal, chosen) = (modal.clone(), icon.map(str::to_string));
          let mut item = PopupMenuItem::new(label).checked(current.as_deref() == icon);
          if let Some(path) = icon.and_then(icon_path) {
            item = item.icon(Icon::empty().path(path));
          }
          menu = menu.item(item.on_click(move |_, _, cx| {
            modal.update(cx, |this, cx| {
              this.draft.icon = chosen.clone();
              cx.notify();
            })
          }));
        }
        menu
      });
    div()
      .relative()
      .flex_none()
      .child(
        div()
          .size_16()
          .flex()
          .items_center()
          .justify_center()
          .rounded_md()
          .text_2xl()
          .bg(look.fill.unwrap_or(colors(cx).surface_alt))
          .text_color(look.text)
          .when_some(look.icon.clone(), |avatar, icon| avatar.child(Icon::empty().path(icon).size_8()))
          .when(look.icon.is_none(), |avatar| avatar.child(look.letter.clone())),
      )
      .child(
        div().absolute().right_neg_2().bottom_neg_2().rounded_md().border_1().border_color(colors(cx).border).bg(cx.theme().background).child(pencil),
      )
  }
}

// The first tab and the dialog's frame.
impl ProjectModal {
  /// The project itself: how it is called and looks, where it stands, and undoing or removing it.
  fn render_general(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let edited = self.edited(cx);
    let defaults = Project::new(edited.path.clone());
    let at_defaults = edited.name.is_none()
      && edited.icon == defaults.icon
      && edited.color == defaults.color
      && edited.disabled_assistants.is_empty()
      && edited.pinned == defaults.pinned
      && edited.editor == defaults.editor;
    let chip = |text: String| div().px_2().py_1().rounded_md().bg(palette.surface_alt).text_size(FONT_SIZE_SM).child(text);
    // What the repository says, under the folder it is about.
    let chips = h_flex()
      .flex_wrap()
      .gap_2()
      .children(self.standing.branch.clone().map(chip))
      .when(self.standing.changed > 0, |chips| chips.child(chip(tr("projectModalUncommittedChanges").to_string())))
      .when(self.standing.remotes > 0, |chips| {
        chips.child(chip(trf("projectModalRemoteS", &[&self.standing.remotes, &(if self.standing.remotes == 1 { "" } else { "s" })])))
      });
    // The avatar beside the name and the folder.
    let identity = h_flex().gap_5().items_start().child(self.render_avatar(cx)).child(
      v_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .child(field(tr("commonName"), muted, Input::new(&self.name).border_color(palette.border)))
        .child(
          h_flex()
            .gap_1()
            .items_center()
            .child(Label::new(display_path(&self.draft.path)).min_w_0().truncate().text_size(FONT_SIZE_SM).text_color(muted))
            .child(Clipboard::new("project-copy-path").value(self.draft.path.display().to_string()).tooltip(tr("commonCopyPath"))),
        )
        .child(chips),
    );
    let reset = Button::new("project-reset")
      .outline()
      .small()
      .label(tr("commonReset"))
      .disabled(at_defaults)
      .on_click(cx.listener(|this, _, window, cx| this.reset(window, cx)));
    let remove = Button::new("project-remove").outline().small().label(tr("commonRemove")).text_color(cx.theme().danger).on_click(cx.listener(
      |this, _, window, cx| {
        window.close_dialog(cx);
        let path = this.saved.path.clone();
        let _ = this.workspace.update(cx, |workspace, cx| workspace.confirm_remove_project(path, window, cx));
      },
    ));
    let actions = card(
      &palette,
      vec![
        row(None, tr("projectModalResetDefaults"), tr("projectModalResetWhat"), reset, cx),
        row(None, trf("projectModalRemoveFrom", &[&ws_product::NAME]), tr("projectModalFilesStay"), remove, cx),
      ],
    );
    v_flex().gap_5().child(identity).child(self.render_placement(cx)).child(actions)
  }
}

// Draw the dialog's content.
impl Render for ProjectModal {
  /// Heading, tabs, the chosen page and the two buttons.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let changed = self.edited(cx) != self.saved || !self.new_category.read(cx).value().trim().is_empty();
    let page = self.page;
    let modal = cx.entity();
    let tabs = segmented(
      "project-modal-tabs",
      Page::ALL.into_iter().map(Page::segment).collect(),
      Page::ALL.iter().position(|each| *each == page).unwrap_or_default(),
      Rc::new(move |at, cx| {
        modal.update(cx, |this, cx| {
          this.page = Page::ALL[at];
          cx.notify();
        })
      }),
      cx,
    );
    // Only the chosen page is built.
    let content = match page {
      Page::General => self.render_general(cx),
      Page::Assistants => v_flex().gap_5().child(self.render_assistants(cx)).child(self.render_assistant_files(cx)),
      Page::Editor => self.render_editor(cx),
    };
    v_flex()
      .child(
        h_flex().px_6().pt_5().pb_4().items_center().child(Label::new(tr("commonProjectSettings")).flex_1().font_weight(FontWeight::SEMIBOLD)).child(
          Button::new("project-close")
            .tooltip(tr("commonClose"))
            .ghost()
            .xsmall()
            .icon(IconName::Close)
            .on_click(|_, window, cx| window.close_dialog(cx)),
        ),
      )
      .child(div().px_6().pb_5().child(tabs))
      // One height for every page, so that the dialog does not jump between tabs. Each page scrolls on its own.
      .child(
        div()
          .id(SharedString::from(format!("project-modal-body-{}", page as usize)))
          .h(rems(27.))
          .overflow_y_scroll()
          .child(div().px_6().pb_6().child(content)),
      )
      .child(
        h_flex()
          .px_6()
          .py_4()
          .gap_2()
          .justify_end()
          .border_t_1()
          .border_color(palette.border)
          .child(Button::new("project-cancel").small().label(tr("commonCancel")).on_click(|_, window, cx| window.close_dialog(cx)))
          .child(Button::new("project-save").primary().small().label(tr("commonSave")).disabled(!changed).on_click(cx.listener(
            |this, _, window, cx| {
              let (edited, category) = (this.edited(cx), this.new_category.read(cx).value().to_string());
              let _ = this.workspace.update(cx, |workspace, cx| workspace.save_project(edited, &category, cx));
              window.close_dialog(cx);
            },
          ))),
      )
  }
}
