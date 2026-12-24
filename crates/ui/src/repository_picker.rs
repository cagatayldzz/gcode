//! The list of repositories of a connected account, to select for cloning.

use crate::components::KeyboardStop as _;
use crate::strings::tr;
use crate::{
  components::selected_style,
  connections::provider_icon,
  hosting_listing::{listing_footer, HostingListing},
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    label::Label,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    v_flex, ActiveTheme as _, Icon, Sizable as _,
  },
  *,
};
use ws_hosting::{Account, KeychainStore, PageCursor, Repository, TokenStore as _};

/// The tallest the list gets before it scrolls.
const LIST_MAX_HEIGHT: Pixels = px(240.);

/// Signals that the selected clone sources changed.
pub(crate) struct RepositoryChosen;

// Let the setup form update its URL field and clone summary.
impl EventEmitter<RepositoryChosen> for RepositoryPicker {}

/// Tracks the loading state of the repository list for a connected account.
enum Listing {
  Loading,
  Loaded(HostingListing<Repository>),
  Failed(SharedString),
}

/// Loads repositories the user can choose as a clone source.
pub(crate) struct RepositoryPicker {
  accounts: Vec<Account>,
  /// Where the accounts' tokens are.
  keychain: KeychainStore,
  selected: usize,
  /// Selected URLs in click order, retained across filters and account changes.
  current: Vec<String>,
  listing: Listing,
  filter: Entity<InputState>,
  /// Which load the shown list belongs to, so that a slow answer for another account is ignored.
  epoch: u64,
  /// Retain the active page request while this picker owns it.
  task: Option<Task<()>>,
  _subscription: Subscription,
}

impl RepositoryPicker {
  /// Initialize the clone source picker from the profile's connected accounts.
  pub fn new(accounts: Vec<Account>, keychain: KeychainStore, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let filter = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Filter loaded repositories")));
    let subscription = cx.subscribe(&filter, |_, _, _: &InputEvent, cx| cx.notify());
    let mut this = Self {
      accounts,
      keychain,
      selected: 0,
      current: Vec::new(),
      listing: Listing::Loading,
      filter,
      epoch: 0,
      task: None,
      _subscription: subscription,
    };
    this.load(None, cx);
    this
  }

  /// Returns the clone sources in the order the user selected them.
  pub fn selection(&self) -> &[String] {
    &self.current
  }

  /// Clears the selected repositories while keeping the loaded list.
  pub fn clear_choice(&mut self, cx: &mut Context<Self>) {
    if !self.current.is_empty() {
      self.current.clear();
      cx.notify();
    }
  }

  /// Fetch the selected account's repository list before refreshing the picker.
  fn load(&mut self, cursor: Option<PageCursor>, cx: &mut Context<Self>) {
    let Some(account) = self.accounts.get(self.selected).cloned() else { return };
    // Keep the loaded rows and current selection while requesting another page.
    let more = cursor.is_some();
    if !more {
      self.listing = Listing::Loading;
    }
    self.epoch += 1;
    let epoch = self.epoch;
    cx.notify();
    let keychain = self.keychain.clone();
    let work = cx.background_executor().spawn(async move {
      let token = keychain
        .get(&account.key())
        .ok_or_else(|| tr("The token is not in the Keychain any more. Disconnect the account in Settings and connect it again.").to_string())?;
      ws_hosting::repository_page(&ws_hosting::Connection { account, token }, cursor.as_ref())
    });
    self.task = Some(cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        if this.epoch == epoch {
          this.task = None;
          // A failed continuation can be retried without discarding loaded repositories.
          match (&mut this.listing, result) {
            (Listing::Loaded(listing), Ok(page)) if more => listing.append(page, |item| &item.clone_url),
            (Listing::Loaded(listing), Err(message)) if more => listing.error = Some(message.to_string().into()),
            (_, Ok(page)) => this.listing = Listing::Loaded(page.into()),
            (_, Err(message)) => this.listing = Listing::Failed(message.to_string().into()),
          }
          cx.notify();
        }
      });
    }));
  }
}

impl Render for RepositoryPicker {
  /// Build the account selector and the current loading, error, or repository list view.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let accounts = self.accounts.iter().enumerate().map(|(index, account)| {
      let chosen = index == self.selected;
      Button::new(SharedString::from(format!("picker-account-{}", account.key())))
        .small()
        .when(chosen, |button| button.custom(selected_style(cx)).bg(cx.theme().primary))
        .when(!chosen, |button| button.ghost())
        .icon(Icon::empty().path(provider_icon(account.provider)))
        .label(account.label())
        .on_click(cx.listener(move |this, _, _, cx| {
          if this.selected != index {
            this.selected = index;
            this.load(None, cx);
          }
        }))
    });
    let query = self.filter.read(cx).value().to_lowercase();
    let body = match &self.listing {
      Listing::Loading => h_flex()
        .gap_2()
        .p_2()
        .items_center()
        .child(Spinner::new().small())
        .child(Label::new(tr("Loading repositories…")).text_color(theme.muted_foreground))
        .into_any_element(),
      Listing::Failed(message) => Label::new(message.clone()).text_color(theme.danger).p_2().into_any_element(),
      Listing::Loaded(found) => {
        let rows: Vec<AnyElement> = found
          .items
          .iter()
          .filter(|repository| query.is_empty() || repository.name.to_lowercase().contains(&query))
          .map(|repository| {
            let url = repository.clone_url.clone();
            let chosen = self.current.contains(&url);
            let (owner, name) = match repository.name.rsplit_once('/') {
              Some((owner, name)) => (Some(format!("{owner}/")), name.to_string()),
              None => (None, repository.name.clone()),
            };
            h_flex()
              .id(SharedString::from(format!("repository-{}", repository.clone_url)))
              .keyboard_row(cx)
              .aria_label(repository.name.clone())
              .gap_2p5()
              .px_2p5()
              .py_1p5()
              .rounded_md()
              .items_center()
              .cursor_pointer()
              .when(chosen, |row| row.bg(palette.selected))
              .when(!chosen, |row| row.hover(|row| row.bg(palette.hover)))
              .child(
                Icon::empty()
                  .path(if repository.private { "icons/lock.svg" } else { "icons/globe.svg" })
                  .size_4()
                  .flex_none()
                  .text_color(theme.muted_foreground),
              )
              .child(
                v_flex()
                  .flex_1()
                  .min_w_0()
                  .child(
                    h_flex()
                      .min_w_0()
                      .overflow_hidden()
                      .whitespace_nowrap()
                      .children(owner.map(|owner| Label::new(owner).text_color(theme.muted_foreground)))
                      .child(Label::new(name).font_weight(FontWeight::SEMIBOLD)),
                  )
                  .when(!repository.description.is_empty(), |column| {
                    column.child(
                      Label::new(repository.description.clone())
                        .text_size(FONT_SIZE_SM)
                        .text_color(theme.muted_foreground)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis(),
                    )
                  }),
              )
              .when(chosen, |row| row.child(Icon::empty().path("icons/check.svg").size_4().flex_none().text_color(palette.accent)))
              .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                // A regular click replaces the selection, while ⌘-click (Ctrl-click on Windows and Linux) toggles just this URL.
                if !event.modifiers().secondary(cx) {
                  this.current.clear();
                  this.current.push(url.clone());
                } else if let Some(index) = this.current.iter().position(|selected| selected == &url) {
                  this.current.remove(index);
                } else {
                  this.current.push(url.clone());
                }
                cx.emit(RepositoryChosen);
                cx.notify();
              }))
              .into_any_element()
          })
          .collect();
        if rows.is_empty() {
          Label::new(if found.items.is_empty() && found.next.is_none() {
            tr("This account has no repositories.")
          } else {
            tr("No repository matches in loaded results.")
          })
          .text_color(theme.muted_foreground)
          .p_2()
          .into_any_element()
        } else {
          v_flex().id("repository-list").max_h(LIST_MAX_HEIGHT).overflow_y_scrollbar().gap_0p5().p_1().children(rows).into_any_element()
        }
      }
    };
    v_flex()
      .gap_2()
      .when(self.accounts.len() > 1, |column| column.child(h_flex().gap_2().flex_wrap().children(accounts)))
      .child(Input::new(&self.filter).border_color(palette.border))
      .when(matches!(self.listing, Listing::Loaded(ref found) if !found.items.is_empty()), |column| {
        column.child(
          Label::new(if cfg!(target_os = "macos") {
            tr("⌘-click to select multiple repositories")
          } else {
            tr("Ctrl-click to select multiple repositories")
          })
          .text_size(FONT_SIZE_SM)
          .text_color(theme.muted_foreground),
        )
      })
      .child(v_flex().rounded_md().border_1().border_color(palette.border).min_h_16().child(body))
      .children(match &self.listing {
        Listing::Loaded(listing) => {
          let next = listing.next.clone();
          Some(listing_footer(
            next.is_some(),
            self.task.is_some(),
            listing.error.clone().or_else(|| listing.status.clone()),
            cx,
            cx.listener(move |this, _, _, cx| {
              this.load(next.clone(), cx);
            }),
          ))
        }
        _ => None,
      })
  }
}
