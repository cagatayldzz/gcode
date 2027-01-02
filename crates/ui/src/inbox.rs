//! The Inbox page of the rail: the issues and pull requests of every project whose repository a connected account serves, listed
//! in a column under its search field and tabs, with the chosen one beside it.

pub(crate) mod data;
mod detail;
mod filter_menu;
mod list;

use crate::{
  chat::Chat,
  inbox_filter::Filter,
  settings::SettingsModel,
  strings::tr,
  workspace::{ListedItem, ListedRepository, Workspace},
};
use data::{Entry, Listing};
use gpui_kit::{
  component::{
    empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
    input::{InputEvent, InputState, TextareaState},
    resizable::{h_resizable, resizable_panel},
    ActiveTheme as _, Icon,
  },
  *,
};
use std::{
  collections::{HashMap, HashSet},
  path::PathBuf,
  sync::Arc,
  time::{Duration, Instant},
};
use ws_conversation::TaskContext;
use ws_hosting::Provider;
use ws_storage::{InboxRead, Project};

/// How long a list is shown again, when the page is opened, before the services are asked once more.
const FRESH: Duration = Duration::from_secs(60);

/// How many rows the list shows at first, and how many more each press of its last button adds.
const PAGE: usize = 25;

/// How far beyond the list's edges rows are built ahead, and the height a row is taken to have until it is measured.
const LIST_OVERDRAW: Pixels = px(200.);
const ROW_HEIGHT_GUESS: Pixels = px(84.);

/// What the page asks of the window.
pub(crate) enum InboxEvent {
  /// Start a conversation about an item, in its project.
  Compose { project: PathBuf, context: TaskContext },
  /// Go to the conversation that was started about an item.
  Open(Entity<Chat>),
  /// Show the page on which accounts are connected.
  Accounts,
  /// List the projects again, which only the window knows.
  Refresh,
  /// The repositories were listed again; the notification center logs what changed.
  Listed(Vec<ListedRepository>),
  /// Start a conversation of its own for each of these items, in its project, and send it right away.
  StartEach(Vec<(PathBuf, TaskContext)>),
}

/// The page and what it has read.
pub(crate) struct InboxPage {
  settings: Entity<SettingsModel>,
  /// The window, which holds the conversations that items are linked to. Read while drawing, so that a started or deleted
  /// conversation shows at once.
  workspace: WeakEntity<Workspace>,
  entries: Vec<Arc<Entry>>,
  read: InboxRead,
  read_file: PathBuf,
  filter: Filter,
  /// Only the items of this service, when one is chosen.
  provider: Option<Provider>,
  search: Entity<InputState>,
  selected: Option<Arc<Entry>>,
  /// The items picked together with ⌘ clicks, by key.
  picked: HashSet<String>,
  /// How many of the listed items have a row; the rest wait behind the button under the last one.
  shown: usize,
  detail: detail::Detail,
  comment: Entity<TextareaState>,
  /// What was written under other items and not sent.
  drafts: HashMap<String, String>,
  loaded_at: Option<Instant>,
  /// The scroll position and row heights of the list.
  list: ListState,
  _load: Option<Task<()>>,
  _subscriptions: Vec<Subscription>,
}

impl EventEmitter<InboxEvent> for InboxPage {}

/// The open items of the repository `id` among `entries`, in the form the notification center logs them.
fn listed_repository(id: &str, entries: &[Arc<Entry>]) -> ListedRepository {
  let items = entries
    .iter()
    .filter(|entry| entry.issue.open && entry.source.id() == id)
    .map(|entry| ListedItem {
      key: entry.key.clone(),
      updated: entry.issue.updated.clone(),
      pull: entry.issue.pull.is_some(),
      title: entry.issue.title.clone(),
      source: format!("{} #{}", entry.source.name, entry.issue.number),
      provider: entry.source.provider(),
      url: entry.issue.url.clone(),
    })
    .collect();
  ListedRepository { id: id.to_string(), items }
}

// Reading the list, and what counts as listed and as unread.
impl InboxPage {
  /// An empty page that keeps its read marks in `read_file`.
  pub(crate) fn new(
    settings: Entity<SettingsModel>,
    workspace: WeakEntity<Workspace>,
    read_file: PathBuf,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("inboxFilter")));
    let comment = cx.new(|cx| TextareaState::new(window, cx).rows(3).placeholder(tr("inboxLeaveComment")));
    let subscriptions = vec![
      cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
        // Other words list other items, which are read from the top again. Focus changes keep the loaded pages.
        if matches!(event, InputEvent::Change) {
          this.first_page();
        }
        cx.notify()
      }),
      cx.subscribe_in(&comment, window, |this, _, event: &InputEvent, window, cx| match event {
        // ⌘↩ sends; a plain return starts a new line.
        InputEvent::PressEnter { secondary: true, .. } => this.send_comment(window, cx),
        _ => cx.notify(),
      }),
    ];
    Self {
      settings,
      workspace,
      entries: Vec::new(),
      read: InboxRead::load(&read_file),
      read_file,
      filter: Filter::default(),
      provider: None,
      search,
      selected: None,
      picked: HashSet::new(),
      shown: PAGE,
      detail: Default::default(),
      comment,
      drafts: HashMap::new(),
      loaded_at: None,
      list: ListState::new(0, ListAlignment::Top, LIST_OVERDRAW).with_uniform_item_height(ROW_HEIGHT_GUESS),
      _load: None,
      _subscriptions: subscriptions,
    }
  }

  /// Whether an open item changed since the user saw it.
  pub(crate) fn unread(&self) -> bool {
    self.entries.iter().any(|entry| entry.issue.open && self.read.unread(&entry.key, &entry.issue.updated))
  }

  /// Asks the services again unless the list was read a moment ago.
  pub(crate) fn refresh_if_stale(&mut self, projects: Vec<Project>, cx: &mut Context<Self>) {
    if self._load.is_none() && self.loaded_at.is_none_or(|at| at.elapsed() >= FRESH) {
      self.refresh(projects, cx);
    }
  }

  /// Lists the repositories of `projects` again.
  pub(crate) fn refresh(&mut self, projects: Vec<Project>, cx: &mut Context<Self>) {
    let accounts = self.settings.read(cx).accounts.clone();
    let closed = self.filter.wants_closed();
    let work = cx.background_executor().spawn(async move { data::list(&projects, &accounts, closed) });
    // A newer request replaces the one that is still on its way.
    self._load = Some(cx.spawn(async move |this, cx| {
      let listing = work.await;
      let _ = this.update(cx, |this, cx| this.listed(listing, cx));
    }));
    cx.notify();
  }

  /// Takes in what a refresh brought.
  fn listed(&mut self, listing: Listing, cx: &mut Context<Self>) {
    self._load = None;
    self.loaded_at = Some(Instant::now());
    // Another window of the profile may have marked items meanwhile.
    self.read = InboxRead::load(&self.read_file);
    let mut changed = false;
    for repository in &listing.repositories {
      let items = listing.entries.iter().filter(|entry| entry.source.id() == *repository);
      changed |= self.read.meet(repository, items.map(|entry| (entry.key.as_str(), entry.issue.updated.as_str())));
    }
    // Closed items are history: they do not ask to be read.
    for entry in listing.entries.iter().filter(|entry| !entry.issue.open) {
      changed |= self.read.mark(&entry.key, &entry.issue.updated);
    }
    // Said on every refresh; the window keeps what it already logged.
    let repositories = listing.repositories.iter().map(|id| listed_repository(id, &listing.entries)).collect();
    cx.emit(InboxEvent::Listed(repositories));
    self.entries = listing.entries;
    // Report each failed repository through the app's notification history, including refreshes that finish offscreen.
    for failure in listing.failures {
      crate::failures::report(failure, cx);
    }
    // The chosen item is shown as the service has it now; one that left the list stays until another is chosen.
    if let Some(chosen) = &self.selected {
      if let Some(entry) = self.entries.iter().find(|entry| entry.key == chosen.key) {
        self.selected = Some(entry.clone());
      }
    }
    if changed {
      self.save_read(cx);
    }
    cx.notify();
  }

  /// Writes the read marks.
  fn save_read(&mut self, cx: &mut Context<Self>) {
    if let Err(error) = self.read.save(&self.read_file) {
      crate::failures::report(crate::strings::trf("inboxMarksNotSaved", &[&error]), cx);
    }
  }

  /// The listed items: those the filters, the search field and the chosen service let through.
  fn visible(&self, cx: &App) -> Vec<Arc<Entry>> {
    let search = self.search.read(cx).value();
    let now = jiff::Timestamp::now().as_second();
    let entries = self.entries.iter().filter(|entry| {
      let subject = crate::inbox_filter::Subject {
        issue: &entry.issue,
        project: &entry.source.project.name(),
        me: &entry.source.signed.connection.account.username,
        age: list::age_of(&entry.issue.updated, now),
      };
      self.provider.is_none_or(|provider| entry.source.provider() == provider) && self.filter.matches(&subject, search.trim())
    });
    entries.cloned().collect()
  }

  /// The conversation of each item that has one, by the item's address.
  fn linked(&self, cx: &App) -> HashMap<String, Entity<Chat>> {
    self.workspace.upgrade().map(|workspace| workspace.read(cx).linked_chats(cx)).unwrap_or_default()
  }

  /// Goes back to the first page, at the top, after what is listed was narrowed or widened.
  fn first_page(&mut self) {
    self.shown = PAGE;
    self.list.scroll_to(ListOffset::default());
  }

  /// Adds the next page of rows. The items were all read already, so nothing is asked of the services.
  fn show_more(&mut self, cx: &mut Context<Self>) {
    self.shown += PAGE;
    cx.notify();
  }

  /// Takes a click on a row: ⌘ adds the item to the pick or takes it out, a plain click lets go of the pick and shows the item.
  fn click_row(&mut self, entry: Arc<Entry>, modifiers: Modifiers, window: &mut Window, cx: &mut Context<Self>) {
    if !modifiers.platform {
      self.picked.clear();
      // The item already shown keeps the part and the scroll position the user is at.
      match self.selected.as_ref().is_some_and(|selected| selected.key == entry.key) {
        true => cx.notify(),
        false => self.select(entry, window, cx),
      }
      return;
    }
    if !self.picked.remove(&entry.key) {
      self.picked.insert(entry.key.clone());
    }
    cx.notify();
  }

  /// Asks the window for a conversation about each of `entries`.
  fn start_each(&mut self, entries: &[Arc<Entry>], cx: &mut Context<Self>) {
    let items = entries.iter().map(|entry| (entry.source.project.path.clone(), entry.task_context())).collect();
    cx.emit(InboxEvent::StartEach(items));
  }

  /// Lets go of the picked items, once their conversations have started.
  pub(crate) fn clear_picked(&mut self, cx: &mut Context<Self>) {
    self.picked.clear();
    cx.notify();
  }

  /// Marks every listed item as read.
  fn mark_all(&mut self, cx: &mut Context<Self>) {
    let mut changed = false;
    for entry in self.visible(cx) {
      changed |= self.read.mark(&entry.key, &entry.issue.updated);
    }
    if changed {
      self.save_read(cx);
      cx.notify();
    }
  }
}

// What the right side says while no item is chosen.
impl InboxPage {
  /// The page's name and what to do to see an item.
  fn render_introduction(&self) -> AnyElement {
    Empty::new()
      .size_full()
      .header(
        EmptyHeader::new()
          .media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Icon::empty().path("icons/circle-dot.svg").size_4()))
          .title(EmptyTitle::new().child(tr("inboxTitle")))
          .description(EmptyDescription::new().child(tr("inboxChooseItem"))),
      )
      .into_any_element()
  }
}

// Draw the column of items at the left and, beside it, the chosen one or the introduction.
impl Render for InboxPage {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let column = self.render_column(cx);
    let main = match self.selected.is_some() {
      true => self.render_detail(cx),
      false => self.render_introduction(),
    };
    // The column's edge is dragged like the sidebar's, and both have the one width.
    let settings = self.settings.clone();
    let split = h_resizable("inbox-split")
      .on_resize(move |state, _, cx| crate::settings::remember_sidebar_width(&settings, state, cx))
      .child(
        resizable_panel()
          .size(crate::settings::sidebar_width(&self.settings, cx))
          .size_range(crate::settings::SIDEBAR_MIN_WIDTH..crate::settings::SIDEBAR_MAX_WIDTH)
          .fixed()
          .child(column),
      )
      .child(resizable_panel().child(div().size_full().min_w_0().child(main)));
    div().size_full().min_w_0().overflow_hidden().text_size(crate::theme::FONT_SIZE).bg(crate::theme::surface(cx.theme().background, cx)).child(split)
  }
}
