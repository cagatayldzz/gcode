//! The Storage page: what the data folder takes and what of it can go, and the button that frees it.

use super::look::tile;
use super::look::Mark;
use super::{card, row, section_title, storage_contents};
use crate::components::{size_label, CenteredModal as _};
use crate::strings::{tr, trf};
use crate::theme::colors;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariant, ButtonVariants as _},
    h_flex,
    notification::Notification,
    spinner::Spinner,
    v_flex, Disableable as _, Icon, Selectable as _, Sizable as _, WindowExt as _,
  },
  *,
};
use std::{path::Path, time::Duration};
use ws_storage::Leftover;

/// The parts of the data folder that are shown by themselves: folder, title and mark.
const PARTS: [(&str, &str, Mark); 6] = [
  ("conversations", "commonConversations", "icons/message-square.svg"),
  ("attachments", "storageAttachments", "icons/paperclip.svg"),
  ("agent-accounts", "commonAgentAccounts", "icons/shield.svg"),
  ("relays", "storageRunOutput", "icons/square-terminal.svg"),
  ("simulator", "storageEmulatorSetup", "icons/smartphone.svg"),
  ("worktrees", "storageWorkCopies", "icons/git-branch.svg"),
];

/// What the folder of everything else leaves out, because each has a row of its own.
const OWN_ROWS: [&str; PARTS.len()] = {
  let mut names = [""; PARTS.len()];
  let mut index = 0;
  while index < PARTS.len() {
    names[index] = PARTS[index].0;
    index += 1;
  }
  names
};

/// How strongly each part is drawn in the bar and in its row's dot, the rest last.
const STRENGTHS: [f32; PARTS.len() + 1] = [1., 0.84, 0.7, 0.56, 0.44, 0.33, 0.2];

/// How old an unused attachment has to be before this page offers it: a newer one may belong to a message still being written.
const ATTACHMENT_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// The ages in days that old session logs can be removed from, each with the words of its button.
const LOG_AGES: [(u64, &str, &str); 3] =
  [(1, "storage-logs-1", "storageOneDay"), (7, "storage-logs-7", "storageSevenDays"), (30, "storage-logs-30", "storageThirtyDays")];

/// The ids of the buttons that choose the age of the design versions, in the order of [`LOG_AGES`].
const DESIGN_AGE_IDS: [&str; LOG_AGES.len()] = ["storage-designs-1", "storage-designs-7", "storage-designs-30"];

/// The time that `days` days take.
fn days_old(days: u64) -> Duration {
  Duration::from_secs(days * 24 * 60 * 60)
}

/// Something this page can remove.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
  /// The output of assistant runs that are over.
  RunOutput,
  /// Attached copies that no conversation or draft names.
  Attachments,
  /// Files the app makes or downloads again.
  Leftover(Leftover),
  /// The agents' session logs that are older than this many days. It loses something, so it is not among [`Item::ALL`].
  SessionLogs(u64),
  /// The versions of designs kept longer ago than this many days. Like the logs, it is not among [`Item::ALL`].
  DesignVersions(u64),
}

impl Item {
  /// Every item, in the order of the rows.
  const ALL: [Self; 5] = [
    Self::RunOutput,
    Self::Leftover(Leftover::SetupDownloads),
    Self::Attachments,
    Self::Leftover(Leftover::Previews),
    Self::Leftover(Leftover::CrashReports),
  ];

  /// The id of the item's button, its title, what removing it means and its mark.
  fn look(self) -> (&'static str, &'static str, &'static str, Mark) {
    match self {
      Self::RunOutput => ("storage-clean-runs", "storageRunOutput", "storageRunOutputHint", "icons/square-terminal.svg"),
      Self::Attachments => ("storage-clean-attachments", "storageUnusedAttachments", "storageUnusedAttachmentsHint", "icons/paperclip.svg"),
      Self::Leftover(Leftover::SetupDownloads) => ("storage-clean-downloads", "storageDownloads", "storageDownloadsHint", "icons/download.svg"),
      Self::Leftover(Leftover::Previews) => ("storage-clean-previews", "storagePreviews", "storagePreviewsHint", "icons/eye.svg"),
      Self::Leftover(Leftover::CrashReports) => {
        ("storage-clean-crashes", "storageCrashReports", "storageCrashReportsHint", "icons/triangle-alert.svg")
      }
      Self::SessionLogs(_) => ("storage-clean-logs", "storageSessionLogs", "storageSessionLogsHint", "icons/shield.svg"),
      Self::DesignVersions(_) => ("storage-clean-designs", "storageDesignVersions", "storageDesignVersionsHint", "icons/palette.svg"),
    }
  }

  /// The bytes removing the item would free now.
  fn size(self, data: &Path) -> u64 {
    let paths = match self {
      Self::RunOutput => ws_conversation::finished_runs(&data.join("relays")),
      // Without the text of the conversations nothing can be called unused.
      Self::Attachments => ws_storage::unused_attachments(data, ATTACHMENT_AGE, saved_in(data)).unwrap_or_else(|error| {
        ws_activity::error("attachments", || format!("unused attachments were not counted: {error}"));
        Vec::new()
      }),
      Self::Leftover(kind) => kind.find(data),
      Self::SessionLogs(days) => ws_storage::old_session_logs(data, days_old(days)),
      Self::DesignVersions(days) => ws_storage::old_design_versions(data, days_old(days)),
    };
    paths.iter().map(|path| size_of(path)).sum()
  }

  /// Removes the item. What is unused is worked out again here, so that nothing named since the page was drawn goes.
  fn remove(self, data: &Path) -> std::io::Result<()> {
    match self {
      Self::RunOutput => ws_conversation::remove_finished_runs(&data.join("relays")),
      Self::Attachments => ws_storage::remove_old_attachments(data, ATTACHMENT_AGE, saved_in(data)).map(drop),
      Self::Leftover(kind) => kind.remove(data),
      Self::SessionLogs(days) => ws_storage::remove_session_logs(data, days_old(days)),
      Self::DesignVersions(days) => ws_storage::remove_design_versions(data, days_old(days)),
    }
  }
}

/// Hands over the text of the conversations of `data`, which the cleanup of attachments has to search.
fn saved_in(data: &Path) -> impl FnOnce(&mut dyn FnMut(&str)) -> std::io::Result<()> + use<> {
  let conversations = data.join("conversations");
  move |visit| ws_conversation::visit_saved_texts(&conversations, visit)
}

/// What one measurement found.
#[derive(Clone, Copy)]
struct Sizes {
  total: u64,
  /// Each of [`PARTS`].
  parts: [u64; PARTS.len()],
  /// The session logs older than each of [`LOG_AGES`].
  logs: [u64; LOG_AGES.len()],
  /// The design versions older than each of [`LOG_AGES`].
  designs: [u64; LOG_AGES.len()],
}

impl Sizes {
  /// Walks the data folder; slow, so never on the interface thread.
  fn measure() -> Self {
    let data = ws_storage::data_dir();
    Self {
      total: size_of(&data),
      parts: PARTS.map(|(folder, ..)| size_of(&data.join(folder))),
      logs: LOG_AGES.map(|(days, ..)| Item::SessionLogs(days).size(&data)),
      designs: LOG_AGES.map(|(days, ..)| Item::DesignVersions(days).size(&data)),
    }
  }
}

/// What removing each of [`Item::ALL`] would free.
type ItemSizes = [u64; Item::ALL.len()];

/// The last measurement, kept while the app runs, so that the page opens with figures and only brings them up to date.
#[derive(Clone, Copy, Default)]
struct LastSizes {
  /// The sizes of the folders.
  sizes: Option<Sizes>,
  /// What could be removed.
  items: Option<ItemSizes>,
}

// Held by the app, since the page itself is dropped with the settings window.
impl Global for LastSizes {}

/// The bytes of a file or of everything in a folder; links are not followed.
pub(super) fn size_of(path: &Path) -> u64 {
  let Ok(metadata) = std::fs::symlink_metadata(path) else { return 0 };
  if !metadata.is_dir() {
    return metadata.len();
  }
  std::fs::read_dir(path).map_or(0, |entries| entries.flatten().map(|entry| size_of(&entry.path())).sum())
}

/// The content of the Storage page.
pub(super) struct StoragePage {
  /// `None` while the folder is first measured.
  sizes: Option<Sizes>,
  /// `None` while what can be removed is counted, which takes longer than measuring the folders.
  items: Option<ItemSizes>,
  /// Whether a cleaning runs, which disables the buttons.
  cleaning: bool,
  /// Which of [`LOG_AGES`] is chosen.
  log_age: usize,
  /// Which of [`LOG_AGES`] is chosen for the design versions.
  design_age: usize,
  /// The running measurement or cleaning.
  job: Option<Task<()>>,
}

impl StoragePage {
  /// Shows the last measurement and measures the data folder again off the interface thread.
  pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
    let LastSizes { sizes, items } = cx.try_global::<LastSizes>().copied().unwrap_or_default();
    let mut page = Self { sizes, items, cleaning: false, log_age: 1, design_age: 1, job: None };
    page.run(Vec::new(), window, cx);
    page
  }

  /// Removes `items` in the background, measures again and, when something was to be removed, says what was freed.
  fn run(&mut self, items: Vec<Item>, window: &mut Window, cx: &mut Context<Self>) {
    let cleaned = !items.is_empty();
    self.cleaning = cleaned;
    // What could be removed before a cleaning is no longer true after it.
    if cleaned {
      self.items = None;
    }
    cx.notify();
    let work = cx.background_spawn(async move {
      let data = ws_storage::data_dir();
      // Measured here and not taken from the page, whose figures may be from an earlier visit.
      let before = if cleaned { size_of(&data) } else { 0 };
      let failed: Vec<String> = items.into_iter().filter_map(|item| item.remove(&data).err().map(|error| error.to_string())).collect();
      (before, Sizes::measure(), failed)
    });
    self.job = Some(cx.spawn_in(window, async move |this, cx| {
      let (before, sizes, failed) = work.await;
      let shown = this.update_in(cx, |this: &mut Self, window, cx| {
        this.sizes = Some(sizes);
        cx.default_global::<LastSizes>().sizes = Some(sizes);
        if cleaned {
          window.push_notification(Notification::info(trf("storageFreed", &[&size_label(before.saturating_sub(sizes.total))])), cx);
        }
        if !failed.is_empty() {
          window.push_notification(crate::failure(trf("storageCleanFailed", &[&(failed.join("; "))])), cx);
        }
        cx.notify();
      });
      // The page was closed meanwhile.
      if shown.is_err() {
        return;
      }
      // Counted after the folders are on screen, since it reads every saved conversation.
      let counted = cx.background_spawn(async move {
        let data = ws_storage::data_dir();
        Item::ALL.map(|item| item.size(&data))
      });
      let items = counted.await;
      let _ = this.update(cx, |this, cx| {
        this.items = Some(items);
        this.cleaning = false;
        cx.default_global::<LastSizes>().items = Some(items);
        cx.notify();
      });
    }));
  }

  /// Asks before removing `items`, naming what goes.
  fn confirm(&mut self, items: Vec<Item>, bytes: u64, window: &mut Window, cx: &mut Context<Self>) {
    let title = SharedString::from(trf("storageCleanQuestion", &[&size_label(bytes)]));
    // Session logs are the one thing that is missed afterwards, so their question says what goes with them.
    let names = SharedString::from(match items.as_slice() {
      [Item::SessionLogs(_)] => tr("storageSessionLogsWarning").to_string(),
      [Item::DesignVersions(_)] => tr("storageDesignVersionsWarning").to_string(),
      items => items.iter().map(|item| tr(item.look().1)).collect::<Vec<_>>().join(", "),
    });
    let page = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (page, items) = (page.clone(), items.clone());
      alert
        .centered_modal()
        .title(title.clone())
        .description(names.clone())
        .confirm()
        .ok_text(tr("commonRemove"))
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          // Only the confirmed press removes anything.
          page.update(cx, |this, cx| this.run(items.clone(), window, cx));
          true
        })
    });
  }

  /// The total and the bar of what takes it, then one row per part with the eye that shows what is in it.
  fn overview(&self, sizes: Sizes, cx: &App) -> Div {
    let palette = colors(cx);
    let data = ws_storage::data_dir();
    let other = sizes.total.saturating_sub(sizes.parts.iter().sum());
    // Largest first, so that the bar and the list read the same way; the rest stays last.
    let mut parts: Vec<(Option<&'static str>, &'static str, Mark, u64)> =
      PARTS.iter().zip(sizes.parts).map(|(&(folder, title, mark), size)| (Some(folder), title, mark, size)).collect();
    parts.sort_by_key(|part| std::cmp::Reverse(part.3));
    parts.push((None, "storageOther", "icons/ellipsis.svg", other));
    parts.retain(|part| part.3 > 0);
    let share = |size: u64| if sizes.total == 0 { 0. } else { size as f32 / sizes.total as f32 };
    let bar = h_flex()
      .h_2()
      .w_full()
      .gap_px()
      .rounded_full()
      .overflow_hidden()
      .bg(palette.surface_alt)
      .children(parts.iter().zip(STRENGTHS).map(|(part, strength)| div().h_full().w(relative(share(part.3))).bg(palette.accent.opacity(strength))));
    let reveal_data = data.clone();
    let reveal =
      Button::new("storage-reveal").small().outline().label(tr("commonRevealInFinder")).on_click(move |_, _, cx| cx.reveal_path(&reveal_data));
    let head = v_flex()
      .p_4()
      .gap_3()
      .child(
        h_flex()
          .justify_between()
          .items_end()
          .child(
            v_flex()
              .child(div().text_color(palette.text_secondary).child(tr("storageTotal")))
              .child(div().text_2xl().font_weight(FontWeight::SEMIBOLD).child(size_label(sizes.total))),
          )
          .child(reveal),
      )
      .child(bar);
    let mut rows = vec![head];
    rows.extend(parts.into_iter().zip(STRENGTHS).map(|((folder, title, mark, size), strength)| {
      // The rest is the data folder itself without the parts listed above it.
      let (path, skip) = match folder {
        Some(folder) => (data.join(folder), Vec::new()),
        None => (data.clone(), OWN_ROWS.to_vec()),
      };
      let eye = Button::new(SharedString::from(format!("storage-show-{title}")))
        .small()
        .ghost()
        .icon(Icon::empty().path("icons/eye.svg"))
        .tooltip(tr("storageShowContents"))
        .on_click(move |_, window, cx| storage_contents::show(tr(title), path.clone(), skip.clone(), window, cx));
      // The dot ties the row to its slice of the bar.
      let dot = div().flex_none().size_2().rounded_full().bg(palette.accent.opacity(strength));
      // A part too small to round to one percent still says that it is there.
      let percent = match (share(size) * 100.).round() as u32 {
        0 => "<1%".to_string(),
        percent => format!("{percent}%"),
      };
      h_flex()
        .gap_3()
        .px_4()
        .py_2()
        .items_center()
        .child(tile(mark, cx))
        .child(h_flex().flex_1().min_w_0().gap_2().items_center().child(div().truncate().child(tr(title))).child(dot))
        .child(div().flex_none().text_color(palette.text_secondary).child(percent))
        .child(h_flex().flex_none().w_20().justify_end().child(size_label(size)))
        .child(eye)
    }));
    card(&palette, rows)
  }

  /// What can be removed, each with its size and button, under a heading that holds the button that removes all of it.
  fn cleanup(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let sizes = self.items.unwrap_or_default();
    let found: Vec<(Item, u64)> = Item::ALL.into_iter().zip(sizes).filter(|(_, size)| *size > 0).collect();
    let bytes: u64 = found.iter().map(|(_, size)| size).sum();
    let rows = Item::ALL.into_iter().zip(sizes).map(|(item, size)| {
      let (id, title, hint, mark) = item.look();
      // An item with nothing to remove says so instead of offering a button that cannot be pressed.
      let control = if self.items.is_none() {
        Spinner::new().into_any_element()
      } else if size == 0 {
        div().text_color(palette.text_secondary).child(tr("storageNothingToClean")).into_any_element()
      } else {
        Button::new(id)
          .small()
          .outline()
          .label(trf("storageClean", &[&size_label(size)]))
          .disabled(self.cleaning)
          .on_click(cx.listener(move |this, _, window, cx| this.confirm(vec![item], size, window, cx)))
          .into_any_element()
      };
      row(mark, tr(title), tr(hint), control, cx)
    });
    let rows = rows.collect();
    let all: Vec<Item> = found.iter().map(|(item, _)| *item).collect();
    let everything = (!all.is_empty()).then(|| {
      Button::new("storage-clean-all")
        .small()
        .primary()
        .label(trf("storageCleanAll", &[&size_label(bytes)]))
        .loading(self.cleaning)
        .disabled(self.cleaning)
        .on_click(cx.listener(move |this, _, window, cx| this.confirm(all.clone(), bytes, window, cx)))
    });
    let heading = h_flex().justify_between().items_center().child(section_title(tr("storageCleanup"))).children(everything);
    v_flex().gap_2().child(heading).child(card(&palette, rows))
  }
}

// The part about the agents' session logs.
impl StoragePage {
  /// The session logs with the age to remove them from, and beside them the conversation database, which is only shown.
  fn session_logs(&self, sizes: Sizes, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let (days, size) = (LOG_AGES[self.log_age].0, sizes.logs[self.log_age]);
    let item = Item::SessionLogs(days);
    let (id, title, hint, mark) = item.look();
    let control = if size == 0 {
      div().text_color(palette.text_secondary).child(tr("storageNothingToClean")).into_any_element()
    } else {
      Button::new(id)
        .small()
        .outline()
        .label(trf("storageClean", &[&size_label(size)]))
        .disabled(self.cleaning)
        .on_click(cx.listener(move |this, _, window, cx| this.confirm(vec![item], size, window, cx)))
        .into_any_element()
    };
    let ages = h_flex().gap_1().children(LOG_AGES.iter().enumerate().map(|(choice, &(_, id, label))| {
      Button::new(id).small().outline().label(tr(label)).selected(choice == self.log_age).on_click(cx.listener(move |this, _, _, cx| {
        // Every age was measured already, so choosing one only redraws.
        this.log_age = choice;
        cx.notify();
      }))
    }));
    // The first of the parts is the folder of the conversations.
    let database = div().text_color(palette.text_secondary).child(size_label(sizes.parts[0]));
    let rows = vec![
      row(mark, tr(title), tr(hint), control, cx),
      row("icons/clock.svg", tr("storageLogsAge"), tr("storageLogsAgeHint"), ages, cx),
      row("icons/message-square.svg", tr("storageDatabase"), tr("storageDatabaseHint"), database, cx),
    ];
    v_flex().gap_2().child(section_title(tr("storageSessionLogs"))).child(card(&palette, rows))
  }
}

// The part about the versions of designs.
impl StoragePage {
  /// The earlier versions of designs with the age to remove them from.
  fn design_versions(&self, sizes: Sizes, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let (days, size) = (LOG_AGES[self.design_age].0, sizes.designs[self.design_age]);
    let item = Item::DesignVersions(days);
    let (id, title, hint, mark) = item.look();
    let control = if size == 0 {
      div().text_color(palette.text_secondary).child(tr("storageNothingToClean")).into_any_element()
    } else {
      Button::new(id)
        .small()
        .outline()
        .label(trf("storageClean", &[&size_label(size)]))
        .disabled(self.cleaning)
        .on_click(cx.listener(move |this, _, window, cx| this.confirm(vec![item], size, window, cx)))
        .into_any_element()
    };
    let ages = h_flex().gap_1().children(LOG_AGES.iter().zip(DESIGN_AGE_IDS).enumerate().map(|(choice, (&(_, _, label), id))| {
      Button::new(id).small().outline().label(tr(label)).selected(choice == self.design_age).on_click(cx.listener(move |this, _, _, cx| {
        this.design_age = choice;
        cx.notify();
      }))
    }));
    let rows = vec![row(mark, tr(title), tr(hint), control, cx), row("icons/clock.svg", tr("storageLogsAge"), tr("storageDesignAgeHint"), ages, cx)];
    v_flex().gap_2().child(section_title(tr("storageDesignVersions"))).child(card(&palette, rows))
  }
}

impl Render for StoragePage {
  /// What the app takes and what of that can go.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let Some(sizes) = self.sizes else { return v_flex().w_full().items_center().child(Spinner::new()) };
    let overview = self.overview(sizes, cx);
    let cleanup = self.cleanup(cx);
    let logs = self.session_logs(sizes, cx);
    let designs = self.design_versions(sizes, cx);
    v_flex().w_full().gap_8().child(overview).child(cleanup).child(logs).child(designs)
  }
}

/// What a paired phone sees of this page: the sizes and what can be removed, after removing the item of `clean` when given.
/// Slow, so never on the interface thread.
pub(crate) fn remote_storage(clean: Option<&str>) -> Result<serde_json::Value, String> {
  let named = |item: Item| match item {
    Item::RunOutput => "run_output",
    Item::Attachments => "attachments",
    Item::Leftover(Leftover::SetupDownloads) => "downloads",
    Item::Leftover(Leftover::Previews) => "previews",
    Item::Leftover(Leftover::CrashReports) => "crash_reports",
    // Logs and design versions lose something, so a phone is not offered them.
    Item::SessionLogs(_) | Item::DesignVersions(_) => "",
  };
  let data = ws_storage::data_dir();
  if let Some(clean) = clean {
    let item = Item::ALL.into_iter().find(|item| named(*item) == clean).ok_or_else(|| tr("remoteNoAction").to_string())?;
    item.remove(&data).map_err(|error| error.to_string())?;
  }
  let items: Vec<serde_json::Value> = Item::ALL.into_iter().map(|item| serde_json::json!({ "id": named(item), "bytes": item.size(&data) })).collect();
  let parts: Vec<serde_json::Value> =
    PARTS.into_iter().map(|(folder, ..)| serde_json::json!({ "id": folder, "bytes": size_of(&data.join(folder)) })).collect();
  Ok(serde_json::json!({ "total": size_of(&data), "parts": parts, "items": items }))
}
