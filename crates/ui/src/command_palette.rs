//! The command palette (⇧⌘P): every command of the menus and the projects in one searchable list.
//!
//! A command is an `Action`, the same one a button, a menu item or a key runs, and comes from the catalog (`command_catalog`), so the
//! palette adds no command of its own.

use crate::{
  command_catalog::{catalog, Spec},
  command_ranking::{rank, ranked},
  components::display_path,
  theme::FONT_SIZE_SM,
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    command::{Command, CommandGroup, CommandItem, CommandState},
    h_flex,
    kbd::Kbd,
    label::Label,
    v_flex, ActiveTheme as _, Sizable as _,
  },
  prelude::FluentBuilder as _,
  *,
};
use std::path::{Path, PathBuf};

/// What choosing an entry does.
pub(crate) enum PaletteCommand {
  /// Runs the action where the window's focus is.
  Action(Box<dyn Action>),
  /// Opens the project.
  Project(PathBuf),
}

impl Clone for PaletteCommand {
  fn clone(&self) -> Self {
    match self {
      Self::Action(action) => Self::Action(action.boxed_clone()),
      Self::Project(path) => Self::Project(path.clone()),
    }
  }
}

/// Sent with the command the user chose.
pub(crate) struct CommandChosen(pub PaletteCommand);

impl EventEmitter<CommandChosen> for CommandPalette {}

/// Sent when the user stars a command or takes the star away, with its English title and the new state.
pub(crate) struct FavoriteToggled(pub &'static str, pub bool);

impl EventEmitter<FavoriteToggled> for CommandPalette {}

/// Associates a searchable label and keywords with the command to dispatch.
pub(crate) struct Entry {
  label: SharedString,
  /// The English title: it stays searchable when the label is translated.
  english: &'static str,
  /// Shown dimmed after the label.
  detail: SharedString,
  keywords: &'static [&'static str],
  command: PaletteCommand,
  /// The open project, marked with a check.
  current: bool,
}

/// Owns the query, selection, and command list for the workspace palette.
pub(crate) struct CommandPalette {
  commands: Vec<Entry>,
  projects: Vec<Entry>,
  /// The English titles of the starred commands, listed first.
  favorites: Vec<String>,
  /// What is typed in the search field; it orders the entries.
  query: SharedString,
  state: Entity<CommandState>,
}

/// The palette's entry for a command of the catalog.
fn entry(spec: Spec) -> Entry {
  Entry {
    label: spec.title.into(),
    english: spec.title,
    detail: SharedString::default(),
    keywords: spec.keywords,
    command: PaletteCommand::Action(spec.action),
    current: false,
  }
}

/// The English titles of every palette command, with the worktree command included.
pub(crate) fn command_english_titles() -> Vec<&'static str> {
  catalog(true).into_iter().filter(|spec| spec.palette).map(|spec| spec.title).collect()
}

/// The commands the palette lists, as entries.
fn commands(worktrees: bool) -> Vec<Entry> {
  catalog(worktrees).into_iter().filter(|spec| spec.palette).map(entry).collect()
}

impl CommandPalette {
  /// `projects` are the folders the app knows with their names; `open` is the one shown now.
  pub fn new(
    projects: Vec<(PathBuf, String)>,
    open: Option<&Path>,
    worktrees: bool,
    favorites: Vec<String>,
    locale: crate::strings::Locale,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let projects = projects
      .into_iter()
      .map(|(path, name)| Entry {
        label: format!("Open Project: {name}").into(),
        english: "",
        detail: display_path(&path).into(),
        keywords: &["switch", "project"],
        current: open == Some(path.as_path()),
        command: PaletteCommand::Project(path),
      })
      .collect();
    // The titles are shown in the interface language; the English ones are still found by typing them.
    let mut commands = commands(worktrees);
    for entry in &mut commands {
      entry.label = crate::strings::command_title(locale, entry.english).into();
    }
    Self { commands, projects, favorites, query: SharedString::default(), state: cx.new(|cx| CommandState::new(window, cx)) }
  }

  /// Give keyboard input to the command palette query.
  pub fn focus(&self, window: &mut Window, cx: &mut App) {
    self.state.update(cx, |state, cx| state.focus(window, cx));
  }

  /// The groups that have entries, in the order they are shown.
  fn sections(&self) -> Vec<(&'static str, Vec<&Entry>)> {
    let starred = |entry: &&Entry| self.favorites.iter().any(|title| title == entry.english);
    // Best match first; with nothing typed the order is the menus'.
    let matching = |entries: &'_ [Entry]| -> Vec<usize> { ranked(entries, |entry| rank(&self.query, &entry.label, entry.english, entry.keywords)) };
    let commands: Vec<&Entry> = matching(&self.commands).into_iter().map(|index| &self.commands[index]).collect();
    let projects: Vec<&Entry> = ranked(&self.projects, |entry| rank(&self.query, &entry.label, &entry.detail, entry.keywords))
      .into_iter()
      .map(|index| &self.projects[index])
      .collect();
    let sections = vec![
      ("Favorites", commands.iter().copied().filter(starred).collect::<Vec<_>>()),
      ("Commands", commands.iter().copied().filter(|entry| !starred(entry)).collect()),
      ("Projects", projects),
    ];
    sections.into_iter().filter(|(_, entries)| !entries.is_empty()).collect()
  }

  /// Run the selected command through the callback supplied by the workspace.
  fn choose(&mut self, section: usize, row: usize, cx: &mut Context<Self>) {
    if let Some(entry) = self.sections().get(section).and_then(|(_, entries)| entries.get(row)) {
      cx.emit(CommandChosen(entry.command.clone()));
    }
  }
}

/// A row: the label, what the entry adds, and the keys that run its action as the keymap has them now.
fn item(entry: &Entry, muted: Hsla, starred: bool, palette: WeakEntity<CommandPalette>) -> CommandItem {
  let label = entry.label.clone();
  let detail = entry.detail.clone();
  let title = entry.english;
  let action = match &entry.command {
    PaletteCommand::Action(action) => Some(action.boxed_clone()),
    PaletteCommand::Project(_) => None,
  };
  CommandItem::new()
    .label(entry.label.clone())
    .keywords(entry.keywords.iter().copied().chain((!entry.english.is_empty()).then_some(entry.english)))
    .checked(entry.current)
    .child(move |window, _| {
      h_flex()
        .w_full()
        .gap_2()
        .items_center()
        .justify_between()
        .child(
          h_flex()
            .gap_2()
            .items_baseline()
            .min_w_0()
            .child(Label::new(label.clone()).whitespace_nowrap())
            .child(Label::new(detail.clone()).text_size(FONT_SIZE_SM).text_color(muted).overflow_hidden().whitespace_nowrap().text_ellipsis()),
        )
        .child(
          h_flex()
            .gap_2()
            .items_center()
            .children(action.as_ref().and_then(|action| Kbd::binding_for_action(action.as_ref(), None, window)).map(|keys| keys.appearance(true)))
            // Projects have no star: they have their own favorites in the project list.
            .when(!title.is_empty(), |end| {
              let palette = palette.clone();
              end.child(
                Button::new(SharedString::from(format!("favorite-{title}")))
                  .ghost()
                  .xsmall()
                  .label(if starred { "★" } else { "☆" })
                  .tooltip(if starred { "Remove from favorites" } else { "Add to favorites" })
                  .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let _ = palette.update(cx, |this, cx| {
                      this.favorites.retain(|favorite| favorite != title);
                      if !starred {
                        this.favorites.push(title.to_owned());
                      }
                      cx.emit(FavoriteToggled(title, !starred));
                      cx.notify();
                    });
                  }),
              )
            }),
        )
    })
}

impl Render for CommandPalette {
  /// Display the query and the current ranked command or project matches.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let this = cx.entity().downgrade();
    let mut palette = Command::new(&self.state)
      .bordered(false)
      // The entries are ranked here, so the Kit shows them all in the order given.
      .filterable(false)
      .on_query({
        let palette = this.clone();
        move |query, _, cx| {
          let query = SharedString::from(query.to_owned());
          let _ = palette.update(cx, |this, cx| {
            this.query = query;
            cx.notify();
          });
        }
      })
      .placeholder("Type a command or a project")
      .empty(move |_, _, _| Label::new("No command matches.").text_color(muted).p_2());
    for (title, entries) in self.sections() {
      let starred = title == "Favorites";
      palette = palette.group(CommandGroup::new().label(title).items(entries.into_iter().map(|entry| item(entry, muted, starred, this.clone()))));
    }
    v_flex().child(palette.on_confirm(move |index, _, cx| {
      let _ = this.update(cx, |this, cx| this.choose(index.section, index.row, cx));
    }))
  }
}
