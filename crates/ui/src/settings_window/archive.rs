//! The Archive page: the conversations that were set aside, searched and grouped by project, to read, bring back or delete one at a
//! time or several together. A project with many of them lists a page at a time, with a button for the next one.

use super::card;
use super::look::{badge, empty};
use crate::chat::Chat;
use crate::labels::time_ago;
use crate::strings::{tr, trf};
use crate::theme::{colors, FONT_SIZE_SM};
use crate::workspace::Workspace;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{InputEvent, InputState},
    label::Label,
    v_flex, Disableable as _, Icon, Sizable as _,
  },
  *,
};
use std::{
  collections::{BTreeMap, HashMap, HashSet},
  time::{Duration, UNIX_EPOCH},
};

/// How many conversations of one project are listed at first, and how many more each press of the button under them adds.
const PAGE: usize = 25;

/// One archived conversation as the page lists it.
struct Entry {
  id: String,
  title: String,
  project: String,
  /// When it last changed, in seconds since 1970.
  updated: u64,
  chat: Entity<Chat>,
}

/// A button at the end of a row, faded until the pointer is over it, so that it is plain which one a click would press. The fade is on
/// a box around it because the button already has a hover style of its own, which leaves no room for another.
fn row_action(button: Button) -> Div {
  div().opacity(0.6).hover(|style| style.opacity(1.)).child(button.cursor_pointer())
}

/// The content of the Archive page.
pub(super) struct ArchivePage {
  workspace: Entity<Workspace>,
  search: Entity<InputState>,
  /// The ids of the ticked conversations. One that the search hides stays ticked but is left out of what the buttons do.
  picked: HashSet<String>,
  /// How many conversations each project lists, by its name; a project that is not here lists the first page.
  shown: HashMap<String, usize>,
  _changes: [Subscription; 2],
}

impl ArchivePage {
  /// Follows the window's conversations and what is typed in the search box.
  pub(super) fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("archiveSearch")));
    let _changes = [
      cx.observe(&workspace, |_, _, cx| cx.notify()),
      cx.subscribe(&search, |this: &mut Self, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
          // Other words list other conversations, so every project starts from its first page again.
          this.shown.clear();
          cx.notify();
        }
      }),
    ];
    Self { workspace, search, picked: HashSet::new(), shown: HashMap::new(), _changes }
  }

  /// The archived conversations whose title or project holds the searched words, newest first.
  fn entries(&self, cx: &App) -> (usize, Vec<Entry>) {
    let query = self.search.read(cx).value().trim().to_lowercase();
    let mut total = 0;
    let mut entries: Vec<Entry> = self
      .workspace
      .read(cx)
      .conversations()
      .iter()
      .filter_map(|chat| {
        let conversation = &chat.read(cx).conversation;
        if !conversation.archived {
          return None;
        }
        total += 1;
        let project = conversation.project.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let found = conversation.title.to_lowercase().contains(&query) || project.to_lowercase().contains(&query);
        found.then(|| Entry {
          id: conversation.id.clone(),
          title: conversation.title.clone(),
          project,
          updated: conversation.updated,
          chat: chat.clone(),
        })
      })
      .collect();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.updated));
    (total, entries)
  }

  /// Brings conversations back to the list of the navigator.
  fn restore(&mut self, chats: &[Entity<Chat>], cx: &mut Context<Self>) {
    for chat in chats {
      self.picked.remove(&chat.read(cx).conversation.id);
      chat.update(cx, |chat, cx| chat.set_archived(false, cx));
    }
    cx.notify();
  }

  /// Asks the window to delete conversations, which confirms first.
  fn delete(&mut self, chats: Vec<Entity<Chat>>, window: &mut Window, cx: &mut Context<Self>) {
    self.workspace.update(cx, |workspace, cx| workspace.confirm_remove_chats(chats, window, cx));
  }

  /// Ticks or unticks the given conversations.
  fn pick(&mut self, ids: &[String], picked: bool, cx: &mut Context<Self>) {
    for id in ids {
      if picked {
        self.picked.insert(id.clone());
      } else {
        self.picked.remove(id);
      }
    }
    cx.notify();
  }

  /// Lists the next page of one project.
  fn show_more(&mut self, project: &str, cx: &mut Context<Self>) {
    *self.shown.entry(project.to_owned()).or_insert(PAGE) += PAGE;
    cx.notify();
  }

  /// The row over the list: the box that ticks everything the search found, listed or not yet, how many there are and what can be done with the ticked ones.
  fn toolbar(&self, entries: &[Entry], cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let ids: Vec<String> = entries.iter().map(|entry| entry.id.clone()).collect();
    let chosen: Vec<Entity<Chat>> = entries.iter().filter(|entry| self.picked.contains(&entry.id)).map(|entry| entry.chat.clone()).collect();
    let status = if chosen.is_empty() { trf("archiveCount", &[&entries.len()]) } else { trf("rowsSelected", &[&chosen.len()]) };
    let (restored, deleted) = (chosen.clone(), chosen.clone());
    h_flex()
      .gap_3()
      .px_4()
      .min_h_8()
      .items_center()
      .child(
        Checkbox::new("archive-pick-all")
          .accessibility_label(tr("archiveSelectAll"))
          .checked(!entries.is_empty() && chosen.len() == entries.len())
          .on_click(cx.listener(move |this, picked: &bool, _, cx| this.pick(&ids, *picked, cx))),
      )
      .child(div().flex_1().child(Label::new(status).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)))
      .child(
        Button::new("archive-restore-picked")
          .small()
          .outline()
          .icon(Icon::empty().path("icons/archive-restore.svg"))
          .label(tr("commonRestore"))
          .disabled(chosen.is_empty())
          .on_click(cx.listener(move |this, _, _, cx| this.restore(&restored, cx))),
      )
      .child(
        Button::new("archive-delete-picked")
          .small()
          .outline()
          .icon(Icon::empty().path("icons/trash.svg"))
          .label(tr("commonDelete"))
          .disabled(chosen.is_empty())
          .on_click(cx.listener(move |this, _, window, cx| this.delete(deleted.clone(), window, cx))),
      )
  }

  /// One conversation: its box, its title and age, which open it, and the buttons that bring it back or delete it.
  fn row(&self, entry: Entry, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let Entry { id, title, updated, chat, .. } = entry;
    let (opened, restored, deleted, workspace, picked_id) = (chat.clone(), chat.clone(), chat, self.workspace.clone(), id.clone());
    h_flex()
      .gap_3()
      .px_4()
      .py_2()
      .items_center()
      .child(
        Checkbox::new(SharedString::from(format!("archive-pick-{id}")))
          .accessibility_label(title.clone())
          .checked(self.picked.contains(&id))
          .on_click(cx.listener(move |this, picked: &bool, _, cx| this.pick(std::slice::from_ref(&picked_id), *picked, cx))),
      )
      .child(
        v_flex()
          .id(SharedString::from(format!("archive-open-{id}")))
          .flex_1()
          .min_w_0()
          .cursor_pointer()
          .test_support()
          .child(div().truncate().font_weight(FontWeight::MEDIUM).child(title))
          .child(Label::new(time_ago(UNIX_EPOCH + Duration::from_secs(updated))).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
          .on_click(move |_, window, cx| workspace.update(cx, |workspace, cx| workspace.open_archived_chat(&opened, window, cx))),
      )
      .child(row_action(
        Button::new(SharedString::from(format!("archive-restore-{id}")))
          .small()
          .ghost()
          .icon(Icon::empty().path("icons/archive-restore.svg"))
          .tooltip(tr("navUnarchiveConversation"))
          .on_click(cx.listener(move |this, _, _, cx| this.restore(std::slice::from_ref(&restored), cx))),
      ))
      .child(row_action(
        Button::new(SharedString::from(format!("archive-delete-{id}")))
          .small()
          .ghost()
          .icon(Icon::empty().path("icons/trash.svg"))
          .tooltip(tr("commonDelete"))
          .on_click(cx.listener(move |this, _, window, cx| this.delete(vec![deleted.clone()], window, cx))),
      ))
  }
}

impl Render for ArchivePage {
  /// The search box, the actions and then one card of conversations per project, with a button under a card that holds back some.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let (total, entries) = self.entries(cx);
    if total == 0 {
      return v_flex().w_full().child(card(&palette, vec![div().child(empty("icons/archive.svg", tr("archiveNone"), cx))]));
    }
    let search = crate::components::soft_input(&self.search, cx).prefix(Icon::empty().path("icons/search.svg").size_4()).cleanable(true);
    let page = v_flex().w_full().gap_4().child(search);
    if entries.is_empty() {
      return page.child(card(&palette, vec![div().child(empty("icons/search.svg", tr("archiveNoMatch"), cx))]));
    }
    let toolbar = self.toolbar(&entries, cx);
    // Projects by name, each keeping its conversations newest first.
    let mut projects: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
    for entry in entries {
      projects.entry(entry.project.clone()).or_default().push(entry);
    }
    let mut groups = Vec::new();
    for (project, entries) in projects {
      let heading =
        h_flex().gap_2().items_center().child(Label::new(&project).font_weight(FontWeight::SEMIBOLD)).child(badge(entries.len().to_string(), cx));
      // Only the listed rows are built; the badge above still counts all of the project's conversations.
      let limit = self.shown.get(&project).copied().unwrap_or(PAGE);
      let next = entries.len().saturating_sub(limit).min(PAGE);
      let rows = entries.into_iter().take(limit).map(|entry| self.row(entry, cx)).collect();
      // The row around the button keeps it at the left and at its own width.
      let more = (next > 0).then(|| {
        h_flex().child(
          Button::new(SharedString::from(format!("archive-more-{project}")))
            .small()
            .outline()
            .label(trf("loadMore", &[&next]))
            .on_click(cx.listener(move |this, _, _, cx| this.show_more(&project, cx))),
        )
      });
      groups.push(v_flex().gap_2().child(heading).child(card(&palette, rows)).children(more));
    }
    page.child(toolbar).children(groups)
  }
}
