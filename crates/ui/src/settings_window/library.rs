//! The Skills, Connectors, Storage and Archive pages: what is kept on disk that assistants use or conversations left behind.

use super::look::{badge, empty, letter_tile, tile, Mark, Tint};
use super::{card, plain_row, section};
use crate::settings::SettingsModel;
use crate::strings::{tr, trf};
use crate::theme::{colors, FONT_SIZE_SM};
use crate::workspace::Workspace;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::InputState,
    label::Label,
    spinner::Spinner,
    switch::Switch,
    v_flex, Sizable as _, WindowExt as _,
  },
  *,
};
use std::path::{Path, PathBuf};

/// Servers many people connect, by name and address. An address is only written when its button is pressed.
const CATALOG: [(&str, &str); 6] = [
  ("linear", "https://mcp.linear.app/mcp"),
  ("notion", "https://mcp.notion.com/mcp"),
  ("sentry", "https://mcp.sentry.dev/mcp"),
  ("vercel", "https://mcp.vercel.com"),
  ("supabase", "https://mcp.supabase.com/mcp"),
  ("stripe", "https://mcp.stripe.com"),
];

/// One skill found on disk.
struct Found {
  name: String,
  description: String,
  /// Whose folder it is in.
  owner: &'static str,
  folder: PathBuf,
}

/// The hue that tells whose folder a skill is in.
fn owner_tint(owner: &str) -> Tint {
  match owner {
    "Claude Code" => Tint::Orange,
    "Codex" => Tint::Cyan,
    "Project" => Tint::Green,
    _ => Tint::Purple,
  }
}

/// The content of the Skills page.
pub(super) struct SkillsPage {
  /// `None` while the folders are being read.
  skills: Option<Vec<Found>>,
  _reading: Task<()>,
}

impl SkillsPage {
  /// Reads the skill folders of the assistants and of the open project off the interface thread.
  pub(super) fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
    let _reading = cx.spawn(async move |this, cx| {
      // Asked from a task: the window that knows the project is the one drawing Settings while this page is made.
      let project = workspace.read_with(cx, |workspace, _| workspace.active_project());
      let work = cx.background_spawn(async move {
        let home = std::env::home_dir().unwrap_or_default();
        let mut folders = vec![
          ("Claude Code", home.join(".claude/skills")),
          ("Codex", home.join(".codex/skills")),
          ("Codex", home.join(".codex/skills/.system")),
          ("Shared", home.join(".agents/skills")),
        ];
        folders.extend(project.map(|project| ("Project", project.join(".claude/skills"))));
        let mut found = Vec::new();
        for (owner, folder) in folders {
          let Ok(entries) = std::fs::read_dir(folder) else { continue };
          for entry in entries.flatten() {
            let Ok(text) = std::fs::read_to_string(entry.path().join("SKILL.md")) else { continue };
            let fallback = entry.file_name().to_string_lossy().into_owned();
            let skill = crate::chat::completion::read_skill(&text, fallback, "");
            found.push(Found { name: skill.name, description: skill.description, owner, folder: entry.path() });
          }
        }
        found.sort_by(|left, right| (left.owner, &left.name).cmp(&(right.owner, &right.name)));
        found
      });
      let skills = work.await;
      let _ = this.update(cx, |this: &mut Self, cx| {
        this.skills = Some(skills);
        cx.notify();
      });
    });
    Self { skills: None, _reading }
  }
}

impl Render for SkillsPage {
  /// Every skill with what it does, whose it is and where it is.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let Some(skills) = &self.skills else { return h_flex().justify_center().child(Spinner::new()) };
    let mut rows: Vec<Div> = skills
      .iter()
      .map(|skill| {
        let folder = skill.folder.clone();
        let owner = if skill.owner == "Shared" || skill.owner == "Project" { tr(skill.owner) } else { skill.owner };
        h_flex()
          .gap_3()
          .px_4()
          .py_3()
          .items_start()
          .child(tile("icons/book-open.svg", Tint::of(&skill.name), cx))
          .child(
            v_flex()
              .flex_1()
              .min_w_0()
              .gap_0p5()
              .child(h_flex().gap_2().items_center().child(Label::new(skill.name.clone()).font_weight(FontWeight::MEDIUM)).child(badge(
                owner.to_string(),
                owner_tint(skill.owner),
                cx,
              )))
              .child(div().line_clamp(3).text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(skill.description.clone())),
          )
          .child(
            Button::new(SharedString::from(format!("skill-reveal-{}", skill.folder.display())))
              .small()
              .ghost()
              .label(tr("commonRevealInFinder"))
              .on_click(move |_, _, cx| cx.reveal_path(&folder)),
          )
      })
      .collect();
    if rows.is_empty() {
      rows.push(div().child(empty(("icons/book-open.svg", Tint::Purple), tr("skillsNone"), cx)));
    }
    v_flex().w_full().child(card(&palette, rows))
  }
}

/// The content of the Connectors page.
pub(super) struct ConnectorsPage {
  model: Entity<SettingsModel>,
  workspace: Entity<Workspace>,
  name: Entity<InputState>,
  address: Entity<InputState>,
  _trust: Subscription,
}

/// The file of the profile's servers.
fn servers_file(model: &Entity<SettingsModel>, cx: &App) -> PathBuf {
  model.read(cx).profile.dir().join("tool_servers.json")
}

impl ConnectorsPage {
  /// Empty boxes for a server of one's own.
  pub(super) fn new(model: Entity<SettingsModel>, workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let name = cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonName")));
    let address = cx.new(|cx| InputState::new(window, cx).placeholder(tr("connectorsAddress")));
    let _trust = cx.observe(&model, |_, _, cx| cx.notify());
    Self { model, workspace, name, address, _trust }
  }

  /// Writes or removes a server and says so when the file could not be changed.
  fn set(&mut self, name: &str, definition: Option<serde_json::Value>, window: &mut Window, cx: &mut Context<Self>) {
    if let Err(error) = ws_storage::set_tool_server(&servers_file(&self.model, cx), name, definition) {
      window.push_notification(crate::failure(trf("connectorsSaveFailed", &[&error])), cx);
    }
    cx.notify();
  }

  /// Adds the server written in the boxes: an `http` address, or a command with its arguments.
  fn add_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let name = self.name.read(cx).value().trim().to_string();
    let address = self.address.read(cx).value().trim().to_string();
    let mut words = address.split_whitespace().map(str::to_string);
    let Some(first) = words.next().filter(|_| !name.is_empty()) else {
      window.push_notification(crate::failure(tr("connectorsIncomplete")), cx);
      return;
    };
    let definition = if first.starts_with("http://") || first.starts_with("https://") {
      serde_json::json!({ "type": "http", "url": address })
    } else {
      serde_json::json!({ "command": first, "args": words.collect::<Vec<_>>() })
    };
    self.set(&name, Some(definition), window, cx);
    for input in [&self.name, &self.address] {
      input.update(cx, |input, cx| input.set_value("", window, cx));
    }
  }
}

impl Render for ConnectorsPage {
  /// The connected servers, the ones offered and the form for another.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let servers = ws_storage::tool_servers_in(&servers_file(&self.model, cx));
    let project = self.workspace.read(cx).active_project();
    let mut rows: Vec<Div> = servers
      .iter()
      .map(|server| {
        // A server runs for a project only once it was allowed there, as the project's settings also show.
        let allow = project.clone().map(|project| {
          let approved = self.model.read(cx).trust.tool_approved(&crate::trust_gate::key(&project), &server.name, &server.signature());
          let (workspace, server) = (self.workspace.clone(), server.clone());
          Switch::new(SharedString::from(format!("connector-allow-{}", server.name)))
            .accessibility_label(tr("connectorsAllow"))
            .label(tr("connectorsAllow"))
            .checked(approved)
            .on_click(move |value, window, cx| {
              let value = *value;
              workspace.update(cx, |workspace, cx| workspace.set_server_approved(&project, &server, value, window, cx))
            })
        });
        let name = server.name.clone();
        let remove = Button::new(SharedString::from(format!("connector-remove-{name}")))
          .small()
          .ghost()
          .label(tr("commonRemove"))
          .on_click(cx.listener(move |this, _, window, cx| this.set(&name, None, window, cx)));
        h_flex()
          .gap_3()
          .px_4()
          .py_3()
          .items_center()
          .child(letter_tile(&server.name, cx))
          .child(
            v_flex()
              .flex_1()
              .min_w_0()
              .child(Label::new(server.name.clone()).font_weight(FontWeight::MEDIUM))
              .child(div().truncate().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(server.runs())),
          )
          .children(allow)
          .child(remove)
      })
      .collect();
    if rows.is_empty() {
      rows.push(div().child(empty(("icons/plug.svg", Tint::Blue), tr("connectorsNone"), cx)));
    }
    let offered: Vec<Div> = CATALOG
      .iter()
      .filter(|(name, _)| !servers.iter().any(|server| server.name == *name))
      .map(|&(name, address)| {
        let add =
          Button::new(SharedString::from(format!("connector-add-{name}"))).small().outline().label(tr("commonAdd")).on_click(
            cx.listener(move |this, _, window, cx| this.set(name, Some(serde_json::json!({ "type": "http", "url": address })), window, cx)),
          );
        h_flex()
          .gap_3()
          .px_4()
          .py_3()
          .items_center()
          .child(letter_tile(name, cx))
          .child(
            v_flex()
              .flex_1()
              .min_w_0()
              .child(Label::new(name).font_weight(FontWeight::MEDIUM))
              .child(div().truncate().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(address)),
          )
          .child(add)
      })
      .collect();
    let own =
      v_flex().gap_2().p_4().child(crate::components::soft_input(&self.name, cx)).child(crate::components::soft_input(&self.address, cx)).child(
        h_flex().justify_end().child(
          Button::new("connector-add-own")
            .small()
            .primary()
            .label(tr("commonAdd"))
            .on_click(cx.listener(|this, _, window, cx| this.add_typed(window, cx))),
        ),
      );
    v_flex()
      .w_full()
      .gap_8()
      .child(section(tr("connectorsConnected"), card(&palette, rows)))
      .children((!offered.is_empty()).then(|| section(tr("connectorsPopular"), card(&palette, offered))))
      .child(section(tr("connectorsOwn"), card(&palette, vec![own])))
      .child(Label::new(tr("connectorsSignIn")).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
  }
}

/// The parts of the data folder that are shown by themselves, by folder name.
const PARTS: [(&str, &str, Mark); 3] = [
  ("conversations", "commonConversations", ("icons/message-square.svg", Tint::Purple)),
  ("attachments", "storageAttachments", ("icons/paperclip.svg", Tint::Orange)),
  ("agent-accounts", "commonAgentAccounts", ("icons/shield.svg", Tint::Green)),
];

/// The bytes of a file or of everything in a folder; links are not followed.
fn size_of(path: &Path) -> u64 {
  let Ok(metadata) = std::fs::symlink_metadata(path) else { return 0 };
  if !metadata.is_dir() {
    return metadata.len();
  }
  std::fs::read_dir(path).map_or(0, |entries| entries.flatten().map(|entry| size_of(&entry.path())).sum())
}

/// A count of bytes in the largest unit that keeps it above one.
fn bytes(count: u64) -> String {
  match count {
    0..1_000 => format!("{count} B"),
    1_000..1_000_000 => format!("{:.1} KB", count as f64 / 1e3),
    1_000_000..1_000_000_000 => format!("{:.1} MB", count as f64 / 1e6),
    _ => format!("{:.1} GB", count as f64 / 1e9),
  }
}

/// The content of the Storage page.
pub(super) struct StoragePage {
  /// The whole folder and then each of [`PARTS`]; `None` while it is measured.
  sizes: Option<(u64, [u64; 3])>,
  _measuring: Task<()>,
}

impl StoragePage {
  /// Measures the data folder off the interface thread.
  pub(super) fn new(cx: &mut Context<Self>) -> Self {
    let work = cx.background_executor().spawn(async {
      let data = ws_storage::data_dir();
      (size_of(&data), PARTS.map(|(folder, ..)| size_of(&data.join(folder))))
    });
    let _measuring = cx.spawn(async move |this, cx| {
      let sizes = work.await;
      let _ = this.update(cx, |this: &mut Self, cx| {
        this.sizes = Some(sizes);
        cx.notify();
      });
    });
    Self { sizes: None, _measuring }
  }
}

impl Render for StoragePage {
  /// The total over what takes it.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let Some((total, parts)) = self.sizes else { return h_flex().justify_center().child(Spinner::new()) };
    let value = |count: u64| div().text_color(palette.text_secondary).child(bytes(count));
    let data = ws_storage::data_dir();
    let mut rows = vec![plain_row(("icons/hard-drive.svg", Tint::Blue), tr("storageTotal"), value(total), cx)];
    rows.extend(PARTS.iter().zip(parts).map(|(&(_, title, mark), size)| plain_row(mark, tr(title), value(size), cx)));
    rows.push(plain_row(("icons/ellipsis.svg", Tint::Gray), tr("storageOther"), value(total.saturating_sub(parts.iter().sum())), cx));
    let reveal = Button::new("storage-reveal").small().outline().label(tr("commonRevealInFinder")).on_click(move |_, _, cx| cx.reveal_path(&data));
    let other = total.saturating_sub(parts.iter().sum());
    let slices = PARTS.iter().zip(parts).map(|(&(_, _, mark), size)| (mark.1, size)).chain([(Tint::Gray, other)]);
    let bar = h_flex().h_3().w_full().gap_px().rounded_full().overflow_hidden().bg(palette.surface_alt).children(slices.map(|(tint, size)| {
      let share = if total == 0 { 0. } else { size as f32 / total as f32 };
      div().h_full().w(relative(share)).bg(tint.color(cx))
    }));
    v_flex().w_full().gap_4().child(bar).child(card(&palette, rows)).child(h_flex().justify_end().child(reveal))
  }
}

/// The content of the Archive page.
pub(super) struct ArchivePage {
  workspace: Entity<Workspace>,
  _changes: Subscription,
}

impl ArchivePage {
  /// Follows the window's conversations.
  pub(super) fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
    let _changes = cx.observe(&workspace, |_, _, cx| cx.notify());
    Self { workspace, _changes }
  }
}

impl Render for ArchivePage {
  /// The archived conversations, newest first, each to bring back or delete.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let mut archived: Vec<_> = self
      .workspace
      .read(cx)
      .conversations()
      .iter()
      .filter_map(|chat| {
        let conversation = &chat.read(cx).conversation;
        let project = conversation.project.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        conversation.archived.then(|| (conversation.updated, conversation.id.clone(), conversation.title.clone(), project, chat.clone()))
      })
      .collect();
    archived.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    let mut rows: Vec<Div> = archived
      .into_iter()
      .map(|(_, id, title, project, chat)| {
        let (restored, deleted, workspace) = (chat.clone(), chat, self.workspace.clone());
        h_flex()
          .gap_3()
          .px_4()
          .py_3()
          .items_center()
          .child(tile("icons/archive.svg", Tint::of(&project), cx))
          .child(
            v_flex()
              .flex_1()
              .min_w_0()
              .child(div().truncate().font_weight(FontWeight::MEDIUM).child(title))
              .child(Label::new(project).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)),
          )
          .child(Button::new(SharedString::from(format!("archive-restore-{id}"))).small().outline().label(tr("navUnarchiveConversation")).on_click(
            cx.listener(move |_, _, _, cx| {
              restored.update(cx, |chat, cx| chat.set_archived(false, cx));
              cx.notify();
            }),
          ))
          .child(
            Button::new(SharedString::from(format!("archive-delete-{id}")))
              .small()
              .ghost()
              .label(tr("commonDelete"))
              .on_click(move |_, window, cx| workspace.update(cx, |workspace, cx| workspace.confirm_remove_chat(deleted.clone(), window, cx))),
          )
      })
      .collect();
    if rows.is_empty() {
      rows.push(div().child(empty(("icons/archive.svg", Tint::Yellow), tr("archiveNone"), cx)));
    }
    v_flex().w_full().child(card(&palette, rows))
  }
}
