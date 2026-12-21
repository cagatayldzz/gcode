//! The panel at the right of a conversation: where it works, the files the assistant wrote and the files it was given.

use super::{mention_files, Chat, ChatEvent};
use crate::{
  mentions::mentions,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    v_flex, ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, WindowExt as _,
  },
  *,
};
use std::path::{Path, PathBuf};
use ws_conversation::Item;

/// The tools that write a file; their one-line summary is the file's path.
const WRITERS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

/// How many sources show before "View all".
const SOURCES_SHOWN: usize = 3;

impl Chat {
  /// The button in the header that shows and hides the panel.
  pub(super) fn render_summary_button(&self, id: &'static str, cx: &mut Context<Self>) -> Button {
    Button::new(id)
      .ghost()
      .small()
      .size_7()
      .rounded_md()
      .icon(Icon::empty().path("panel/summary.svg"))
      .selected(self.summary_open)
      .tooltip("Toggle thread details")
      .on_click(cx.listener(|this, _, _, cx| {
        this.summary_open = !this.summary_open;
        cx.notify();
      }))
  }

  /// The files the assistant wrote in this conversation, each once, in the order they were first written.
  fn outputs(&self) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for item in &self.conversation.items {
      let Item::Tool { name, summary, output: Some(_), failed: false, .. } = item else { continue };
      let path = self.conversation.folder.join(summary);
      if WRITERS.contains(&name.as_str()) && !found.contains(&path) {
        found.push(path);
      }
    }
    found
  }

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
      .gap_3()
      .px_2()
      .py_1()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .hover(|row| row.bg(palette.hover))
      .child(Icon::empty().path(icon).size_4().text_color(cx.theme().muted_foreground))
      .child(Label::new(text).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
  }

  /// A row of a file, which opens it.
  fn file_row(&self, list: &'static str, path: PathBuf, icon: &'static str, cx: &mut Context<Self>) -> AnyElement {
    let name = path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
    let id = SharedString::from(format!("{list}:{}", path.display()));
    Self::summary_row(id, icon, name, cx).on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::Open(path.clone())))).into_any_element()
  }

  /// The panel.
  pub(super) fn render_summary(&self, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let heading = |title: &'static str| h_flex().px_2().h_8().items_center().child(Label::new(title).flex_1().text_color(muted));
    let note = |text: &'static str| div().px_2().text_size(FONT_SIZE_SM).text_color(muted).child(text);

    let written = self.outputs();
    let outputs_empty = written.is_empty();
    let chevron = if self.outputs_open { IconName::ChevronDown } else { IconName::ChevronRight };
    let mut outputs = v_flex().child(
      h_flex()
        .id("summary-outputs")
        .px_2()
        .h_8()
        .gap_1()
        .items_center()
        .cursor_pointer()
        .child(Label::new("Outputs").text_color(muted))
        .child(Icon::new(chevron).size_3().text_color(muted))
        .on_click(cx.listener(|this, _, _, cx| {
          this.outputs_open = !this.outputs_open;
          cx.notify();
        })),
    );
    if self.outputs_open {
      if written.is_empty() {
        outputs = outputs.child(note("No files written yet."));
      }
      outputs = outputs.children(written.into_iter().map(|path| self.file_row("output", path, "icons/file-text.svg", cx)));
    }

    let given = self.sources(cx);
    let (input, folder) = (self.input.clone(), self.conversation.folder.clone());
    let add = Button::new("summary-attach")
      .ghost()
      .small()
      .icon(IconName::Plus)
      .tooltip("Attach files")
      .on_click(cx.listener(move |_, _, window, cx| mention_files(input.clone(), folder.clone(), false, window, cx)));
    let total = given.len();
    let shown = if self.sources_all { total } else { SOURCES_SHOWN.min(total) };
    let mut sources = v_flex().child(heading("Sources").child(add));
    if total == 0 {
      sources = sources.child(note("No files attached yet."));
    }
    sources = sources.children(given.into_iter().take(shown).map(|path| {
      let icon = if is_image(&path) { "icons/image.svg" } else { "icons/file.svg" };
      self.file_row("source", path, icon, cx)
    }));
    if total > SOURCES_SHOWN {
      let label = if self.sources_all { "View less" } else { "View all" };
      sources = sources.child(Self::summary_row("summary-all".into(), "icons/link.svg", label.to_string(), cx).text_color(muted).on_click(
        cx.listener(|this, _, _, cx| {
          this.sources_all = !this.sources_all;
          cx.notify();
        }),
      ));
    }

    // The rows that say where the conversation works, over its changes.
    let folder = self.conversation.folder.clone();
    let place = if self.conversation.folder == self.conversation.project { "Local checkout" } else { "Worktree" };
    let plain = |icon: &'static str, text: &'static str| {
      h_flex().gap_3().px_2().h_7().items_center().child(Icon::empty().path(icon).size_4().text_color(muted)).child(Label::new(text))
    };
    let open_code = Self::summary_row("summary-open-code".into(), "icons/code-xml.svg", "Open in VS Code".to_string(), cx).on_click(cx.listener(
      move |_, _, window, cx| {
        // The command line tool first; on a Mac the application itself when the tool is not installed.
        let started = std::process::Command::new("code").arg(&folder).spawn().or_else(|_| {
          if cfg!(target_os = "macos") {
            std::process::Command::new("open").args(["-a", "Visual Studio Code"]).arg(&folder).spawn()
          } else {
            Err(std::io::Error::new(std::io::ErrorKind::NotFound, "code is not installed"))
          }
        });
        if let Err(error) = started {
          window.push_notification(crate::failure(format!("Could not open VS Code: {error}")), cx);
        }
      },
    ));
    let add_script = Self::summary_row("summary-add-script".into(), "icons/plus.svg", "Add project script".to_string(), cx)
      .on_click(cx.listener(|_, _, window, cx| window.dispatch_action(Box::new(crate::ShowProjectScripts), cx)));
    let branch = Self::branch(&self.conversation.folder)
      .map(|branch| Self::summary_row("summary-branch".into(), "icons/git-branch.svg", branch.to_string(), cx));
    let top =
      v_flex().p_2().child(plain("icons/laptop.svg", "This computer")).child(plain("icons/folder.svg", place)).child(open_code).child(add_script);
    let middle = v_flex().p_2().border_t_1().border_color(palette.border).children(branch).child(
      Self::summary_row("summary-changes".into(), "icons/file-diff.svg", "Changes".to_string(), cx)
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Review))),
    );
    // The files the assistant wrote and the files it was given, when there are any, under the rows.
    let files = (!outputs_empty || total > 0).then(|| {
      v_flex()
        .id("summary-body")
        .max_h(rems(20.))
        .overflow_y_scroll()
        .p_2()
        .gap_2()
        .border_t_1()
        .border_color(palette.border)
        .child(outputs)
        .child(sources)
    });
    div()
      .id("chat-summary")
      // A column at the right of the conversation, which gives up that width; under the header (as tall as `header_bar`), so that
      // the card never covers its buttons.
      .flex_none()
      .h_full()
      .pt(rems(3.))
      .pr_3()
      .pl_1()
      .w(rems(20.))
      .child(
        v_flex().w_full().rounded_xl().border_1().border_color(palette.border).bg(cx.theme().background).child(top).child(middle).children(files),
      )
      .into_any_element()
  }
}

/// Whether a file is a picture, for its icon.
fn is_image(path: &Path) -> bool {
  let extension = path.extension().and_then(|extension| extension.to_str()).map(str::to_ascii_lowercase);
  matches!(extension.as_deref(), Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "svg"))
}
