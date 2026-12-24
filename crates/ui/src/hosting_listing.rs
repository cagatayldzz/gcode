//! Retained UI state shared by paginated repository and pull request lists.

use crate::strings::tr;
use gpui_kit::component::{button::Button, label::Label, v_flex, ActiveTheme as _, Sizable as _};
use gpui_kit::{AnyElement, App, ClickEvent, IntoElement as _, ParentElement as _, SharedString, Styled as _, Window};
use ws_hosting::{ListingPage, PageCursor};

/// Holds the rows already shown and the next page the user can request.
#[derive(Clone)]
pub(crate) struct HostingListing<T> {
  pub items: Vec<T>,
  pub next: Option<PageCursor>,
  pub status: Option<SharedString>,
  pub error: Option<SharedString>,
}

// Preserve the existing rows when moving to a new page or when a page fails.
impl<T> HostingListing<T> {
  /// Apply another page, updating an existing row if the provider repeats its identity.
  pub fn append<K: PartialEq>(&mut self, page: ListingPage<T>, key: impl Fn(&T) -> &K) {
    for item in page.items {
      if let Some(existing) = self.items.iter_mut().find(|existing| key(existing) == key(&item)) {
        *existing = item;
      } else {
        self.items.push(item);
      }
    }
    self.next = page.next;
    self.error = None;
    if let Some(status) = page.status {
      self.status = Some(status.into());
    }
  }
}

// Convert provider text to a shared string when it becomes retained UI state.
impl<T> From<ListingPage<T>> for HostingListing<T> {
  /// Start a new listing from its first page.
  fn from(page: ListingPage<T>) -> Self {
    Self { items: page.items, next: page.next, status: page.status.map(Into::into), error: None }
  }
}

/// Show provider status and a shared control for fetching the next page.
pub(crate) fn listing_footer(
  next: bool,
  busy: bool,
  status: Option<SharedString>,
  cx: &App,
  load: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
  v_flex()
    .children(status.map(|text| Label::new(text).text_color(cx.theme().muted_foreground)))
    .children(next.then(|| Button::new("hosting-load-more").small().label(tr("commonLoadMore")).loading(busy).on_click(load)))
    .into_any_element()
}
