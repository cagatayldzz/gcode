//! The command palette (⇧⌘P): every command of the menus and the projects in one searchable list.
//!
//! A command is an `Action`, the same one a button, a menu item or a key runs, and comes from the catalog (`command_catalog`), so the
//! palette adds no command of its own.

use crate::strings::{tr, trf};
use crate::{
  command_catalog::{catalog, Spec},
  command_ranking::{rank, ranked},
  components::display_path,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    command::{Command, CommandGroup, CommandItem, CommandState},
    h_flex,
    input::{Input, InputEvent, InputState},
    kbd::Kbd,
    label::Label,
    v_flex, ActiveTheme as _, Icon, IconName, IndexPath, Sizable as _,
  },
  prelude::FluentBuilder as _,
  *,
};
use std::path::{Path, PathBuf};

/// How tall the list of entries grows before it scrolls.
const LIST_HEIGHT: Pixels = px(420.);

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
  /// The search field. The palette draws it itself, with the key that closes it beside.
  search: Entity<InputState>,
  state: Entity<CommandState>,
  _search: Subscription,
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

/// The English titles of every palette command, as the catalog lists them.
pub(crate) fn command_english_titles() -> Vec<&'static str> {
  catalog().into_iter().filter(|spec| spec.palette).map(|spec| spec.title).collect()
}

/// The commands the palette lists, as entries.
fn commands() -> Vec<Entry> {
  catalog().into_iter().filter(|spec| spec.palette).map(entry).collect()
}

impl CommandPalette {
  /// `projects` are the folders the app knows with their names; `open` is the one shown now.
  pub fn new(
    projects: Vec<(PathBuf, String)>,
    open: Option<&Path>,
    favorites: Vec<String>,
    locale: crate::strings::Locale,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let projects = projects
      .into_iter()
      .map(|(path, name)| Entry {
        label: trf("commandPaletteOpenProjectName", &[&name]).into(),
        english: "",
        detail: display_path(&path).into(),
        keywords: &["switch", "project"],
        current: open == Some(path.as_path()),
        command: PaletteCommand::Project(path),
      })
      .collect();
    // The titles are shown in the interface language; the English ones are still found by typing them.
    let mut commands = commands();
    for entry in &mut commands {
      entry.label = crate::strings::translate(locale, entry.english).into();
    }
    let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("commandPaletteTypeACommandOrAProject")));
    let typed = cx.subscribe_in(&search, window, |this, search, event: &InputEvent, window, cx| {
      if let InputEvent::Change = event {
        this.query = search.read(cx).value();
        this.select_first(window, cx);
        cx.notify();
      }
    });
    let state = cx.new(|cx| CommandState::new(window, cx));
    Self { commands, projects, favorites, query: SharedString::default(), search, state, _search: typed }
  }

  /// Highlights the best entry, after the list or the query changed.
  fn select_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let state = self.state.clone();
    window.defer(cx, move |window, cx| state.update(cx, |state, cx| state.set_selected_index(Some(IndexPath::default()), window, cx)));
  }

  /// Give keyboard input to the command palette query.
  pub fn focus(&self, window: &mut Window, cx: &mut App) {
    self.search.read(cx).focus_handle(cx).focus(window, cx);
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
    let favorites = (tr("commonFavorites"), commands.iter().copied().filter(starred).collect::<Vec<_>>());
    let actions = (tr("commonActions"), commands.iter().copied().filter(|entry| !starred(entry)).collect());
    let projects = (tr("commonProjects"), projects);
    // The navigator already lists the projects: the palette finds one only by what is typed, after the commands.
    let sections = match self.query.is_empty() {
      true => vec![favorites, actions],
      false => vec![favorites, actions, projects],
    };
    sections.into_iter().filter(|(_, entries)| !entries.is_empty()).collect()
  }

  /// Run the selected command through the callback supplied by the workspace.
  fn choose(&mut self, section: usize, row: usize, cx: &mut Context<Self>) {
    if let Some(entry) = self.sections().get(section).and_then(|(_, entries)| entries.get(row)) {
      cx.emit(CommandChosen(entry.command.clone()));
    }
  }
}

/// The icon of an entry: the area its title names.
fn entry_icon(entry: &Entry) -> &'static str {
  let title = entry.english;
  let has = |word: &str| title.contains(word);
  match () {
    _ if matches!(entry.command, PaletteCommand::Project(_)) => "icons/folder.svg",
    _ if has("Git") => "icons/git-branch.svg",
    _ if has("Terminal") => "icons/square-terminal.svg",
    _ if has("Search") || has("Find") || has("Go to") => "icons/search.svg",
    _ if has("Settings") || has("Shortcuts") || has("Profile") => "icons/settings.svg",
    _ if has("File") || has("Save") || has("Line") => "icons/file.svg",
    _ => "icons/command.svg",
  }
}

/// A row: the icon, the title with its area and what the entry adds after it, the star and the keys that run its action as the keymap
/// has them now.
fn item(entry: &Entry, starred: bool, palette: WeakEntity<CommandPalette>) -> CommandItem {
  // "Git: Bisect" reads as "Bisect" with "Git" after it.
  let (area, label) = match entry.label.split_once(": ") {
    Some((area, rest)) => (Some(SharedString::from(area.to_string())), SharedString::from(rest.to_string())),
    None => (None, entry.label.clone()),
  };
  let detail = match &entry.command {
    PaletteCommand::Project(_) => Some(entry.detail.clone()),
    PaletteCommand::Action(_) => area,
  };
  let title = entry.english;
  let icon = entry_icon(entry);
  let current = entry.current;
  let action = match &entry.command {
    PaletteCommand::Action(action) => Some(action.boxed_clone()),
    PaletteCommand::Project(_) => None,
  };
  CommandItem::new().label(entry.label.clone()).child(move |window, cx| {
    let muted = cx.theme().muted_foreground;
    let surface = cx.theme().secondary;
    // Shown on the starred rows and on the row under the pointer, so the list stays quiet.
    let star = (!title.is_empty()).then(|| {
      let palette = palette.clone();
      div().flex_none().when(!starred, |star| star.opacity(0.).group_hover("palette-row", |star| star.opacity(1.))).child(
        Button::new(SharedString::from(format!("favorite-{title}")))
          .ghost()
          .xsmall()
          .icon(Icon::empty().path(if starred { "icons/star-fill.svg" } else { "icons/star.svg" }).text_color(if starred {
            cx.theme().warning
          } else {
            muted
          }))
          .tooltip(if starred { tr("commonRemoveFromFavorites") } else { tr("commonAddToFavorites") })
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
    });
    h_flex()
      .group("palette-row")
      .w_full()
      .h_7()
      .gap_3()
      .items_center()
      .child(
        div()
          .size_6()
          .flex_none()
          .flex()
          .items_center()
          .justify_center()
          .rounded_md()
          .bg(surface)
          .child(Icon::empty().path(icon).size_3p5().text_color(muted)),
      )
      .child(Label::new(label.clone()).whitespace_nowrap())
      .child(
        div().flex_1().min_w_0().children(
          detail
            .clone()
            .map(|detail| Label::new(detail).text_size(FONT_SIZE_SM).text_color(muted).overflow_hidden().whitespace_nowrap().text_ellipsis()),
        ),
      )
      .when(current, |row| row.child(Icon::new(IconName::Check).xsmall()))
      .children(star)
      .children(action.as_ref().and_then(|action| Kbd::binding_for_action(action.as_ref(), None, window)).map(|keys| keys.appearance(true)))
  })
}

/// The search field, with the key that closes the palette beside it.
fn header(search: &Entity<InputState>, cx: &App) -> Div {
  let muted = cx.theme().muted_foreground;
  h_flex()
    .px_4()
    .py_2p5()
    .gap_2()
    .items_center()
    .border_b_1()
    .border_color(cx.theme().border)
    .child(Icon::new(IconName::Search).text_color(muted))
    .child(div().flex_1().child(Input::new(search).appearance(false)))
    .child(div().text_xs().text_color(muted).child("esc"))
}

/// The keys that work.
fn footer(cx: &App) -> Div {
  h_flex()
    .px_4()
    .py_2()
    .gap_4()
    .items_center()
    .border_t_1()
    .border_color(cx.theme().border)
    .text_xs()
    .text_color(cx.theme().muted_foreground)
    .child(h_flex().gap_1().child("↑↓").child(tr("commandPaletteNavigate")))
    .child(h_flex().gap_1().child("↵").child(tr("commonOpen")))
    .child(div().flex_1())
    .child(h_flex().gap_1().child("esc").child(tr("commonClose")))
}

impl Render for CommandPalette {
  /// The search field, the ranked entries under their headings, and the keys that work.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let this = cx.entity().downgrade();
    // Inside the palette's header, so that the arrows and Escape pressed in the field reach the list.
    let field = self.search.clone();
    let mut palette = Command::new(&self.state)
      .bordered(false)
      // The entries are ranked here, so the Kit shows them all in the order given; the search field is the palette's own.
      .searchable(false)
      .filterable(false)
      .header(move |_, _, cx| header(&field, cx))
      .footer(move |_, _, cx| footer(cx))
      // The app's own background, so that the palette belongs to the theme in every look.
      .bg(colors(cx).background)
      .rounded(cx.theme().radius_lg)
      .max_h(LIST_HEIGHT)
      .empty(move |_, _, _| Label::new(tr("commonNoCommandMatches")).text_color(muted).p_4());
    for (title, entries) in self.sections() {
      let starred = title == tr("commonFavorites");
      palette = palette.group(CommandGroup::new().label(title).items(entries.into_iter().map(|entry| item(entry, starred, this.clone()))));
    }
    v_flex().child(palette.on_confirm(move |index, _, cx| {
      let _ = this.update(cx, |this, cx| this.choose(index.section, index.row, cx));
    }))
  }
}
