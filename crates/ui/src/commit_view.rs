//! A commit of the History tab shown in the main area: its message and the diff of one of its files.

use crate::{
  diff_table::{prepare, table_controls, DiffTable},
  settings::SettingsModel,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    avatar::Avatar,
    button::{Button, ButtonVariants as _},
    clipboard::Clipboard,
    h_flex,
    label::Label,
    menu::{DropdownMenu as _, PopupMenuItem},
    spinner::Spinner,
    v_flex, ActiveTheme as _, Icon, Sizable as _,
  },
  *,
};
use std::path::PathBuf;
use ws_git::CommitDetail;

/// The size of the commit message in its box: one step below the small text of the interface.
const MESSAGE_FONT_SIZE: Pixels = px(11.);

/// How tall the menu of a commit's files grows before it scrolls.
const FILE_MENU_HEIGHT: Pixels = px(384.);

/// The tallest the commit message grows to: a few lines when folded, most of the window when unfolded; longer messages scroll.
const MESSAGE_FOLDED_HEIGHT: Rems = rems(6.5);
const MESSAGE_UNFOLDED_HEIGHT: Rems = rems(28.);

/// Tracks the asynchronous state of the selected commit details.
pub(crate) enum Load<T> {
  Loading,
  Ready(T),
  Failed(SharedString),
}

/// Shows commit metadata and loads a patch for the chosen changed file.
pub(crate) struct CommitView {
  /// The settings of the profile, for the size of code.
  settings: Entity<SettingsModel>,
  root: PathBuf,
  id: String,
  detail: Load<CommitDetail>,
  selected: Option<PathBuf>,
  /// The file asked for while the commit is still being read.
  wanted: Option<PathBuf>,
  diff: Load<Entity<DiffTable>>,
  /// Which commit and file the answers being awaited belong to, so a late one for another is ignored.
  epoch: u64,
  /// The message box is unfolded to show more of the message, and the details of the commit are written out.
  message_unfolded: bool,
  message_scroll: ScrollHandle,
  /// The subject and its fold button are drawn in the window's title band instead of above the details.
  title_in_band: bool,
}

impl CommitView {
  /// Create the commit detail viewer with no commit or file selected.
  pub fn new(settings: Entity<SettingsModel>) -> Self {
    Self {
      settings,
      root: PathBuf::new(),
      id: String::new(),
      detail: Load::Loading,
      selected: None,
      wanted: None,
      diff: Load::Loading,
      epoch: 0,
      message_unfolded: false,
      message_scroll: ScrollHandle::new(),
      title_in_band: false,
    }
  }

  /// Chooses whether the subject is drawn in the title band (the window then asks for it with `band_title`) or above the details.
  pub fn set_title_in_band(&mut self, in_band: bool) {
    self.title_in_band = in_band;
  }

  /// The subject of the commit with the button that folds its message, as one row for the title band. Nothing while it loads.
  pub fn band_title(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let Load::Ready(detail) = &self.detail else { return None };
    Some(self.title_row(detail.info.summary.clone().into(), cx).h_full().items_center().into_any_element())
  }

  /// The subject and the button that folds the message: a long subject goes down onto further lines, and the button stays at the top right.
  fn title_row(&self, summary: SharedString, cx: &mut Context<Self>) -> Div {
    let unfolded = self.message_unfolded;
    h_flex()
      .w_full()
      .gap_2()
      .px_4()
      .py_2()
      .items_start()
      .child(div().flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).whitespace_normal().child(summary))
      .child(
        div().flex_none().child(
          Button::new("commit-message-toggle")
            .ghost()
            .xsmall()
            .icon(Icon::empty().path(if unfolded { "icons/fold-vertical.svg" } else { "icons/unfold-vertical.svg" }))
            .tooltip(if unfolded { "Fold the message" } else { "Unfold the message" })
            .on_click(cx.listener(|this, _, _, cx| {
              this.message_unfolded = !this.message_unfolded;
              cx.notify();
            })),
        ),
      )
  }

  /// Shows another commit of the repository at `root`, the first of its files selected.
  pub fn show(&mut self, root: PathBuf, id: String, cx: &mut Context<Self>) {
    if self.root == root && self.id == id {
      return;
    }
    self.root = root.clone();
    self.id = id.clone();
    self.detail = Load::Loading;
    self.selected = None;
    self.wanted = None;
    self.diff = Load::Loading;
    self.message_scroll.set_offset(point(px(0.), px(0.)));
    self.epoch += 1;
    let epoch = self.epoch;
    cx.notify();
    let work = cx.background_executor().spawn(async move { ws_git::commit_detail(&root, &id) });
    cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        if this.epoch != epoch {
          return;
        }
        match result {
          Ok(detail) => {
            let first = this.wanted.take().or_else(|| detail.files.first().map(|change| change.path.clone()));
            this.detail = Load::Ready(detail);
            match first {
              Some(file) => this.select_file(file, cx),
              None => this.diff = Load::Failed("This commit changed no files.".into()),
            }
          }
          Err(message) => this.detail = Load::Failed(message.into()),
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// Shows one file of a commit, as when it is chosen under the commit in the graph.
  pub fn show_file(&mut self, root: PathBuf, id: String, file: PathBuf, cx: &mut Context<Self>) {
    if self.root == root && self.id == id && matches!(self.detail, Load::Ready(_)) {
      return self.select_file(file, cx);
    }
    self.show(root, id, cx);
    self.wanted = Some(file);
  }

  /// Switch the detail pane to the selected path in the commit.
  fn select_file(&mut self, file: PathBuf, cx: &mut Context<Self>) {
    // Choosing the file already shown leaves its diff (and scroll position) alone, unless that diff failed to load.
    if self.selected.as_ref() == Some(&file) && !matches!(self.diff, Load::Failed(_)) {
      return;
    }
    self.selected = Some(file.clone());
    self.diff = Load::Loading;
    self.epoch += 1;
    let (epoch, root, id) = (self.epoch, self.root.clone(), self.id.clone());
    cx.notify();
    let theme = crate::diff_view::highlight_theme(cx);
    let work = cx.background_executor().spawn(async move {
      let patch = ws_git::commit_file_diff(&root, &id, &file)?;
      crate::diff_view::warm(&theme, &patch);
      prepare(&theme, &patch, &file)
    });
    cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        if this.epoch != epoch {
          return;
        }
        this.diff = match result {
          Ok(prepared) => {
            let settings = this.settings.clone();
            Load::Ready(cx.new(|cx| DiffTable::new(prepared, settings, cx)))
          }
          Err(message) => Load::Failed(message.into()),
        };
        cx.notify();
      });
    })
    .detach();
  }

  /// The menu of the commit's files, for moving between them from the diff.
  fn file_menu(&self, detail: &CommitDetail, cx: &mut Context<Self>) -> impl IntoElement {
    let view = cx.entity();
    let selected = self.selected.clone();
    let files: Vec<PathBuf> = detail.files.iter().map(|change| change.path.clone()).collect();
    let label = if files.len() == 1 { "1 file".to_string() } else { format!("{} files", files.len()) };
    Button::new("commit-files").ghost().xsmall().label(label).dropdown_caret(true).dropdown_menu(move |menu, _, _| {
      files.iter().fold(menu.scrollable(true).max_h(FILE_MENU_HEIGHT), |menu, file| {
        let (view, chosen) = (view.clone(), file.clone());
        menu.item(
          PopupMenuItem::new(file.display().to_string())
            .checked(selected.as_ref() == Some(file))
            .on_click(move |_, _, cx| view.update(cx, |view, cx| view.select_file(chosen.clone(), cx))),
        )
      })
    })
  }
}

impl Render for CommitView {
  /// Show commit metadata above the patch of the selected file.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let message = |text: SharedString, danger: bool| {
      Label::new(text).p_4().text_color(if danger { theme.danger } else { theme.muted_foreground }).into_any_element()
    };
    let spinner = || {
      h_flex()
        .gap_2()
        .p_4()
        .items_center()
        .child(Spinner::new().small())
        .child(Label::new("Loading…").text_color(theme.muted_foreground))
        .into_any_element()
    };
    let detail = match &self.detail {
      Load::Loading => return v_flex().size_full().child(spinner()),
      Load::Failed(error) => return v_flex().size_full().child(message(error.clone(), true)),
      Load::Ready(detail) => detail,
    };
    let id = detail.info.id.clone();
    let unfolded = self.message_unfolded;
    let copy = |id: String| {
      Clipboard::new(SharedString::from(format!("copy-commit-id-{id}")))
        .value(id)
        .accessibility_label("Copy the full commit id")
        .tooltip("Copy the full commit id")
    };
    let muted = theme.muted_foreground;
    let title = (!self.title_in_band).then(|| self.title_row(detail.info.summary.clone().into(), cx));
    // The message as it was written (a fixed-width font keeps lists and wrapped lines as typed), in a box that scrolls.
    let body_box = (!detail.body.is_empty()).then(|| {
      let height = if unfolded { MESSAGE_UNFOLDED_HEIGHT } else { MESSAGE_FOLDED_HEIGHT };
      // The scrollbar has a strip of its own beside the message, shown only while the message is taller than its box.
      h_flex()
        .w_full()
        .min_w_0()
        .max_h(height)
        .overflow_hidden()
        .border_y_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .child(
          div().id("commit-message").flex_1().min_w_0().max_h(height).overflow_y_scroll().track_scroll(&self.message_scroll).child(
            div()
              .w_full()
              .min_w_0()
              .px_4()
              .py_2()
              .font_family(theme.mono_font_family.clone())
              .text_size(MESSAGE_FONT_SIZE)
              .whitespace_normal()
              .child(detail.body.clone()),
          ),
        )
        .child(crate::components::scrollbar_strip(&self.message_scroll, "commit-message-scrollbar", cx))
    });
    let author = |name: &str, text: String| {
      let letter: SharedString = name.trim().chars().take(1).flat_map(char::to_uppercase).collect::<String>().into();
      h_flex()
        .gap_2()
        .items_center()
        .child(Avatar::new().name(letter).xsmall())
        .child(Label::new(text).text_size(FONT_SIZE_SM).text_color(palette.text))
    };
    let stats = h_flex()
      .gap_3()
      .items_center()
      .child(Label::new(format!("+{}", detail.additions)).text_size(FONT_SIZE_SM).text_color(palette.new))
      .child(Label::new(format!("-{}", detail.deletions)).text_size(FONT_SIZE_SM).text_color(palette.deleted));
    // Folded, the author and the co-authors share one line.
    let people =
      std::iter::once(detail.info.author.as_str()).chain(detail.info.co_authors.iter().map(|(name, _)| name.as_str())).collect::<Vec<_>>().join(", ");
    let footer = if unfolded {
      let name =
        if detail.author_email.is_empty() { detail.info.author.clone() } else { format!("{} <{}>", detail.info.author, detail.author_email) };
      v_flex()
        .gap_1()
        .px_4()
        .py_2()
        .child(author(&detail.info.author, name))
        .children(
          detail.info.co_authors.iter().map(|(name, email)| author(name, if email.is_empty() { name.clone() } else { format!("{name} <{email}>") })),
        )
        .child(
          h_flex()
            .gap_2()
            .items_center()
            .child(Icon::empty().path("icons/git-commit-horizontal.svg").size_4().text_color(muted))
            .child(Label::new(detail.info.id.clone()).text_size(FONT_SIZE_SM).text_color(palette.text))
            .child(copy(id.clone())),
        )
        .child(
          h_flex()
            .gap_2()
            .items_center()
            .child(Icon::empty().path("icons/diff.svg").size_4().text_color(muted))
            .child(Label::new(format!("{} added lines", detail.additions)).text_size(FONT_SIZE_SM).text_color(palette.new))
            .child(Label::new(format!("{} removed lines", detail.deletions)).text_size(FONT_SIZE_SM).text_color(palette.deleted)),
        )
        .into_any_element()
    } else {
      h_flex()
        .gap_3()
        .px_4()
        .py_1p5()
        .items_center()
        .justify_between()
        .child(
          h_flex()
            .gap_2()
            .items_center()
            .child(author(&detail.info.author, people.clone()))
            .child(Icon::empty().path("icons/git-commit-horizontal.svg").size_4().text_color(muted))
            .child(Label::new(detail.info.short.clone()).text_size(FONT_SIZE_SM).text_color(palette.text))
            .child(copy(id.clone())),
        )
        .child(stats)
        .into_any_element()
    };
    let header = v_flex()
      .flex_none()
      .w_full()
      .min_w_0()
      .overflow_hidden()
      .border_b_1()
      .border_color(palette.border)
      .children(title)
      .children(body_box)
      .child(footer);
    // The kind of change of the chosen file, for the mark at the end of the path.
    let selected_kind = self.selected.as_ref().and_then(|file| detail.files.iter().find(|change| &change.path == file)).map(|change| change.kind);
    let diff = match &self.diff {
      Load::Loading => spinner(),
      Load::Failed(error) => message(error.clone(), false),
      Load::Ready(table) => v_flex()
        .size_full()
        .min_h_0()
        // The path on the left, the buttons that move through the changes and set the diff at the right end.
        .child(
          h_flex()
            .flex_none()
            .gap_2()
            .px_4()
            .py_1p5()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(palette.border)
            .child(
              div()
                .flex_1()
                .min_w_0()
                .children(self.selected.as_ref().map(|file| crate::components::file_path_bar("commit", &file.to_string_lossy(), None, cx))),
            )
            .child(div().flex_none().child(self.file_menu(detail, cx)))
            .child(div().flex_none().child(table_controls(table)))
            .children(selected_kind.map(|kind| div().flex_none().child(crate::components::change_kind_mark(kind, cx)))),
        )
        .child(div().flex_1().min_h_0().min_w_0().child(table.clone()))
        .into_any_element(),
    };
    v_flex().size_full().min_w_0().bg(crate::theme::surface(theme.background, cx)).child(header).child(div().flex_1().min_h_0().min_w_0().child(diff))
  }
}
