//! The panel at the right of a conversation: where it works, the files the assistant wrote and the files it was given.

use super::{Chat, ChatEvent};
use crate::components::KeyboardStop as _;
use crate::strings::{tr, trf};
use crate::{
  components::{actions_section, server_rows, side_card, CardAct},
  mentions::mentions,
  menu::MenuOnRightClick as _,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    menu::PopupMenuItem,
    tooltip::Tooltip,
    v_flex, ActiveTheme as _, Icon, IconName, Sizable as _,
  },
  prelude::*,
  *,
};
use std::path::{Path, PathBuf};
use ws_conversation::Item;

/// How many sources show before "View all".
const SOURCES_SHOWN: usize = 8;

/// How many pictures stand side by side; together they are as wide as the other content of the card.
const PICTURE_COLUMNS: u16 = 4;

impl Chat {
  /// The files attached to the messages, and to the one being written, each once.
  fn sources(&self, cx: &App) -> Vec<PathBuf> {
    let written = self.input.read(cx).value().to_string();
    let sent = self.conversation.items.iter().filter_map(|item| match item {
      Item::User { text, .. } => Some(text.as_str()),
      _ => None,
    });
    let mut found: Vec<PathBuf> = Vec::new();
    for path in sent.chain([written.as_str()]).flat_map(mentions) {
      let path = self.conversation.folder.join(path);
      if !found.contains(&path) {
        found.push(path);
      }
    }
    found
  }

  /// A clickable line with an icon.
  fn summary_row(id: SharedString, icon: &'static str, text: String, cx: &App) -> Stateful<Div> {
    let palette = colors(cx);
    h_flex()
      .id(id)
      .keyboard_row(cx)
      .aria_label(text.clone())
      .gap_2p5()
      .px_2()
      .py_0p5()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .hover(|row| row.bg(palette.hover))
      .child(Icon::empty().path(icon).size_4().text_color(cx.theme().muted_foreground))
      .child(Label::new(text).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
  }

  /// The row of the branch this conversation's work goes to, with the branch it goes into when that is another one; a click or
  /// its menu changes the name.
  fn own_branch_row(&self, name: String, base: Option<String>, cx: &mut Context<Self>) -> AnyElement {
    let chat = cx.entity().downgrade();
    let (text, tip) = match base {
      Some(base) => (trf("summaryNameBase", &[&name, &base]), trf("summaryThreadsWorkName", &[&name, &base])),
      None => (name.clone(), trf("summaryThreadsWorkGoes", &[&name])),
    };
    let tip = SharedString::from(tip);
    let row = Self::summary_row("summary-own-branch".into(), "icons/git-branch.svg", text, cx)
      .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
      .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::RenameBranch)))
      // A plain element is seen by the headless tests only when it says so.
      .test_support();
    div()
      .id("summary-own-branch-menu")
      .child(row)
      .native_context_menu(
        move |shown, _, _| {
          let chat = chat.clone();
          shown.item(PopupMenuItem::new(tr("commonEditEllipsis")).icon(Icon::empty().path("icons/pencil.svg")).on_click(move |_, _, cx| {
            let _ = chat.update(cx, |_, cx| cx.emit(ChatEvent::RenameBranch));
          }))
        },
        cx,
      )
      .into_any_element()
  }

  /// A row of a file, which opens it.
  fn file_row(&self, list: &'static str, path: PathBuf, icon: &'static str, cx: &mut Context<Self>) -> AnyElement {
    let name = path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
    let id = SharedString::from(format!("{list}:{}", path.display()));
    Self::summary_row(id, icon, name, cx).on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::Open(path.clone())))).into_any_element()
  }

  /// A picture among the sources, as a small thumbnail; a click shows it large.
  fn source_thumbnail(&self, path: PathBuf, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let name = SharedString::from(path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default());
    let (shown, file) = (path.clone(), path.clone());
    let tile = div()
      .id(SharedString::from(format!("source:{}", path.display())))
      .test_support()
      .keyboard_stop(cx)
      .aria_label(name.clone())
      // As wide as its column of the grid, and square.
      .w_full()
      .aspect_square()
      .rounded_md()
      .overflow_hidden()
      .border_1()
      .border_color(palette.border)
      .cursor_pointer()
      .hover(|tile| tile.border_color(palette.accent))
      .child(img(path).size_full().object_fit(ObjectFit::Cover))
      .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
      .on_click(cx.listener(move |_, _, _, cx| {
        cx.emit(ChatEvent::ShowImage(shown.clone()));
      }));
    self.with_picture_menu(tile, &file, true, cx)
  }

  /// The panel.
  pub(super) fn render_summary(&self, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let heading = |title: &'static str| h_flex().px_2().h_8().items_center().child(Label::new(title).flex_1().text_color(muted));
    let note = |text: &'static str| div().px_2().text_size(FONT_SIZE_SM).text_color(muted).child(text);

    // Outputs is left out altogether until the assistant has written a file: an empty list has nothing to open.
    let written = self.conversation.written_files();
    let outputs = (!written.is_empty()).then(|| {
      let chevron = if self.outputs_open { IconName::ChevronDown } else { IconName::ChevronRight };
      let toggle = h_flex()
        .id("summary-outputs")
        .test_support()
        .keyboard_row(cx)
        .aria_label(tr("summaryOutputs"))
        .px_2()
        .h_8()
        .gap_1()
        .items_center()
        .cursor_pointer()
        .child(Label::new(tr("summaryOutputs")).text_color(muted))
        .child(Icon::new(chevron).size_3().text_color(muted))
        .on_click(cx.listener(|this, _, _, cx| {
          this.outputs_open = !this.outputs_open;
          cx.notify();
        }));
      let files = self.outputs_open.then(|| written.into_iter().map(|path| self.file_row("output", path, "icons/file-text.svg", cx)));
      v_flex().child(toggle).children(files.into_iter().flatten())
    });

    let given = self.sources(cx);
    let add = Button::new("summary-attach")
      .ghost()
      .small()
      .icon(IconName::Plus)
      // Pulled out by the room around its icon, so that the plus and not the empty button ends level with the rows.
      .mr_neg_1p5()
      .tooltip(tr("summaryAttachFiles"))
      .on_click(cx.listener(|this, _, window, cx| this.pick_attachments(false, window, cx)));
    let total = given.len();
    let shown = if self.sources_all { total } else { SOURCES_SHOWN.min(total) };
    let mut sources = v_flex().child(heading(tr("summarySources")).child(add));
    if total == 0 {
      sources = sources.child(note(tr("summaryNoFilesAttached")));
    }
    // Pictures show as thumbnails in a row of their own, other files as lines under them.
    let (pictures, others): (Vec<_>, Vec<_>) = given.into_iter().take(shown).partition(|path| is_image(path));
    if !pictures.is_empty() {
      let tiles = pictures.into_iter().map(|path| self.source_thumbnail(path, cx));
      sources = sources.child(div().grid().grid_cols(PICTURE_COLUMNS).gap_1p5().px_2().pb_1().children(tiles));
    }
    sources = sources.children(others.into_iter().map(|path| self.file_row("source", path, "icons/file.svg", cx)));
    if total > SOURCES_SHOWN {
      let label = if self.sources_all { tr("summaryViewLess") } else { tr("summaryViewAll") };
      // As wide as the pictures over it: the margin is the inset of the content, so the fill does not reach past them.
      let toggle = h_flex()
        .id("summary-all")
        .test_support()
        .keyboard_row(cx)
        .aria_label(label)
        .mx_2()
        .h_7()
        .items_center()
        .justify_center()
        .rounded_md()
        .cursor_pointer()
        .text_size(FONT_SIZE_SM)
        .text_color(muted)
        .hover(|row| row.bg(palette.hover))
        .child(label)
        .on_click(cx.listener(|this, _, _, cx| {
          this.sources_all = !this.sources_all;
          cx.notify();
        }));
      sources = sources.child(toggle);
    }

    // The project's actions and servers, and the changes of the conversation.
    let chat = cx.entity().downgrade();
    let act: CardAct = std::rc::Rc::new(move |request, _, cx| {
      let _ = chat.update(cx, |_, cx| cx.emit(ChatEvent::Card(request)));
    });
    let servers = server_rows(&self.servers, act.clone(), cx).map(|rows| v_flex().p_1p5().border_t_1().border_color(palette.border).child(rows));
    let current = self.checked_out.as_ref().map(|branch| branch.to_string());
    // Outside a repository there is no branch for the work, whatever name was kept.
    let own = current.is_some().then(|| self.conversation.own_branch().map(str::to_owned)).flatten();
    let base = self.conversation.branch.as_ref().map(|branch| branch.base.clone());
    // What the folder has checked out is a row of its own only where it says something the thread's row does not: the thread has
    // no branch at all, or it started from another one.
    let checked_out = current.filter(|current| match (&own, &base) {
      (None, _) => true,
      (Some(_), Some(base)) => base != current,
      (Some(_), None) => false,
    });
    let checked_out = checked_out.map(|current| {
      let aside = own.is_some();
      let tip = SharedString::from(trf("summaryCheckedOutFolder", &[&current]));
      let icon = if aside { "icons/folder.svg" } else { "icons/git-branch.svg" };
      Self::summary_row("summary-branch".into(), icon, current, cx)
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .when(aside, |row| row.child(div().ml_auto().flex_none().text_size(FONT_SIZE_SM).text_color(muted).child(tr("summaryCheckedOut"))))
        .test_support()
    });
    // Without a repository there is no git step to take, only an approval that settles the conversation.
    let git = (self.checked_out.is_some() || self.conversation.approvable()).then(|| self.render_git_actions(cx));
    let own = own.map(|name| {
      let base = base.filter(|base| *base != name);
      self.own_branch_row(name, base, cx)
    });
    // Each group of rows stands under a quiet word for what it is.
    let caption = |title: &'static str| div().px_2().pb_0p5().text_size(FONT_SIZE_SM).text_color(muted).child(title);
    let top = v_flex().p_1p5().border_t_1().border_color(palette.border).child(actions_section(&self.actions, self.saved_actions, act, cx));
    let middle = v_flex()
      .p_1p5()
      .border_t_1()
      .border_color(palette.border)
      .child(caption(tr("commonRepository")))
      .children(own)
      .children(checked_out)
      .child(
        Self::summary_row("summary-changes".into(), "icons/file-diff.svg", tr("commonChanges").to_string(), cx)
          // How much changed stands at the end of the row, in the colors of the list the row opens.
          .children(self.changed_lines.map(|(added, removed)| {
            h_flex()
              .id("summary-changed-lines")
              .test_support()
              .keyboard_row(cx)
              .aria_label(tr("commonReviewChanges"))
              .flex_none()
              .ml_auto()
              .gap_1()
              .text_size(FONT_SIZE_SM)
              .child(div().text_color(palette.new).child(format!("+{added}")))
              .child(div().text_color(palette.deleted).child(format!("-{removed}")))
          }))
          .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Review))),
      )
      .children(git);
    // The files the assistant wrote and the files it was given, when there are any, under the rows.
    let files = (outputs.is_some() || total > 0)
      .then(|| v_flex().id("summary-body").p_1p5().gap_1p5().border_t_1().border_color(palette.border).children(outputs).child(sources));
    // The session and the context come first, as the figure in the header promises.
    let session = self.render_session_card(cx);
    div()
      .id("chat-summary")
      // A column at the right of the conversation, under the header, which gives up that width.
      .flex_none()
      .h_full()
      // The column scrolls as a whole: a card taller than the conversation, as when the terminal is open under it, stays inside
      // the view instead of running over the panel below.
      .overflow_y_scroll()
      // The same gap around the card as at its right, so it sits evenly in the corner and at the end of the scroll.
      .pr_3()
      .pl_1()
      .py_3()
      .w(rems(17.))
      .child(side_card(cx).child(session).child(top).child(middle).children(servers).children(files).child(self.render_tasks(cx)))
      .into_any_element()
  }
}

/// Whether a file is a picture, for its icon.
fn is_image(path: &Path) -> bool {
  let extension = path.extension().and_then(|extension| extension.to_str()).map(str::to_ascii_lowercase);
  matches!(extension.as_deref(), Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "svg"))
}
