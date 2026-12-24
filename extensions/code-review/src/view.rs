//! What the Code Review panel shows: the list in the sidebar, and in the main area the chosen pull request or issue, or the form for
//! a new issue.

use crate::{key, Order, Participation, ReviewPanel, Scope, Status};
use ws_extensions::{ago, ButtonStyle, Entry, Gap, ItemAction, MenuEntry, Node, Post, Provider, TextStyle, Tone, NOT_TRUSTED};
use ws_tracker::Service;

/// The label of the button that starts a new one.
fn new_label(panel: &ReviewPanel) -> &'static str {
  if panel.provider == Some(Provider::AzureDevOps) {
    "New work item"
  } else {
    "New issue"
  }
}

/// A button with only an icon.
fn icon_button(id: &str, icon: &str, tooltip: &str) -> Node {
  Node::button(id).icon(icon).tooltip(tooltip).button_style(ButtonStyle::Ghost)
}

/// A button with words.
fn button(id: &str, label: &str, style: ButtonStyle) -> Node {
  Node::button(id).label(label).button_style(style)
}

/// A line of text with a style and a color.
fn label(text: impl Into<String>, style: TextStyle, tone: Tone) -> Node {
  Node::text(text).style(style).tone(tone)
}

/// The actions in the context menu of a row: pin, close or reopen, link, open in the browser, and delete where the service allows it.
fn row_menu(panel: &ReviewPanel, item: &crate::Issue) -> Vec<ItemAction> {
  let pinned = panel.pinned.contains(&key(item));
  let mut actions = vec![ItemAction::new("pin", if pinned { "Unpin" } else { "Pin" }).icon("icons/pin.svg")];
  // A merged pull request cannot be opened again.
  if !merged(item) {
    actions.push(ItemAction::new("toggle", if item.open { "Close" } else { "Reopen" }).icon(if item.open {
      "icons/circle-check.svg"
    } else {
      "icons/circle-dot.svg"
    }));
  }
  actions.push(ItemAction::new("link", "Copy link").icon("icons/link.svg"));
  actions.push(ItemAction::new("browser", "Open in browser"));
  if item.pull.is_none() && panel.provider.is_some_and(can_delete) {
    actions.push(ItemAction::new("delete", "Delete").icon("icons/trash.svg").confirm(
      format!("Delete #{}?", item.number),
      format!("\"{}\" is deleted for good. This cannot be undone.", item.title),
      "Delete",
    ));
  }
  actions
}

/// Whether the item is a pull request that was merged.
fn merged(item: &crate::Issue) -> bool {
  item.pull.as_ref().is_some_and(|pull| pull.merged)
}

/// The mark and color that say what an item is and where it stands.
fn mark(item: &crate::Issue) -> (&'static str, Tone) {
  match &item.pull {
    Some(pull) if pull.merged => ("icons/git-merge.svg", Tone::Accent),
    Some(_) if !item.open => ("icons/git-pull-request-closed.svg", Tone::Danger),
    Some(pull) if pull.draft => ("icons/git-pull-request-draft.svg", Tone::Muted),
    Some(_) => ("icons/git-pull-request.svg", Tone::Success),
    None if item.open => ("icons/circle-dot.svg", Tone::Success),
    None => ("icons/circle-check.svg", Tone::Accent),
  }
}

/// Whether the service of `provider` can delete an issue.
fn can_delete(provider: Provider) -> bool {
  service(provider).can_delete()
}

/// The service a provider of the contract stands for.
fn service(provider: Provider) -> Service {
  match provider {
    Provider::GitHub => Service::GitHub,
    Provider::GitLab => Service::GitLab,
    Provider::AzureDevOps => Service::AzureDevOps,
  }
}

/// The rows of the matching items of the chosen kind, with identities tied to their kind and number.
fn rows(panel: &ReviewPanel) -> Vec<Node> {
  panel
    .matching()
    .into_iter()
    .filter(|item| match panel.scope {
      Scope::All => true,
      Scope::Pulls => item.pull.is_some(),
      Scope::Issues => item.pull.is_none(),
    })
    .map(|item| {
      let (icon, tone) = mark(item);
      Node::entry(Entry {
        id: key(item),
        title: item.title.clone(),
        author: item.author.clone(),
        when: ago(&item.created),
        number: format!("#{}", item.number),
        icon: Some(icon.to_string()),
        tone,
        selected: panel.selected.as_ref().is_some_and(|selected| key(selected) == key(item)),
        pinned: panel.pinned.contains(&key(item)),
        menu: row_menu(panel, item),
      })
    })
    .collect()
}

/// What the list says when it has nothing to list: what it means and what to do about it.
fn nothing(panel: &ReviewPanel) -> Node {
  if !panel.error.is_empty() {
    // The project is not trusted: say what that costs and offer the dialog that fixes it.
    if panel.error == NOT_TRUSTED {
      return Node::column([
        Node::empty("Trust needed", panel.error.clone()).icon("icons/info.svg"),
        Node::row([button("trust", "Trust Project", ButtonStyle::Primary)]).center(),
      ])
      .gap(Gap::None);
    }
    // The host refused the token: a private repository needs a token that may read it, so say so and offer the page that fixes it.
    if panel.credential_refused {
      return Node::column([
        Node::empty(
          "Permission needed",
          format!(
            "The token of your account cannot read this repository. If it is private, give the token access to it and the Issues and Pull requests permissions (Read and write for a fine-grained token, or the `repo` scope for a classic one). {}",
            panel.error
          ),
        )
        .icon("icons/info.svg"),
        Node::row([button("accounts", "Open Accounts", ButtonStyle::Primary)]).center(),
      ])
      .gap(Gap::None);
    }
    return Node::column([Node::empty("Cannot show the list", panel.error.clone()).icon("icons/info.svg")]).gap(Gap::None);
  }
  if panel.filtered() || panel.scope != Scope::All {
    let title = match panel.scope {
      Scope::All => "Nothing found",
      Scope::Pulls => "No pull requests found",
      Scope::Issues => "No issues found",
    };
    return Node::column([
      Node::empty(title, "Try another filter or clear the filters.").icon("icons/list-filter.svg"),
      Node::row([button("clear", "Clear filters", ButtonStyle::Outline)]).center(),
    ])
    .gap(Gap::None);
  }
  Node::column([
    Node::empty("Nothing to review", "No pull request or issue is open.").icon("icons/git-pull-request.svg"),
    Node::row([button("new", new_label(panel), ButtonStyle::Primary)]).center(),
  ])
  .gap(Gap::None)
}

/// The menu of the order of the list.
fn sort_menu(panel: &ReviewPanel) -> Node {
  Node::menu_button(
    "sort",
    "icons/arrow-up-down.svg",
    "Sort",
    [
      MenuEntry::Heading("Sort by".into()),
      MenuEntry::choice("sort:newest", "Newest", panel.order == Order::Newest),
      MenuEntry::choice("sort:updated", "Recently updated", panel.order == Order::Updated),
    ],
  )
}

/// The menu of the filters: the state, the user's part in an item and its labels.
fn filter_menu(panel: &ReviewPanel) -> Node {
  let status = |id: &str, label: &str, icon: &str, status: Status| MenuEntry::choice(id, label, panel.status == status).icon(icon);
  let who = |id: &str, label: &str, who: Participation| MenuEntry::choice(id, label, panel.who == who);
  let mut entries = vec![
    MenuEntry::Heading("Status".into()),
    status("state:open", "Opened", "icons/circle-dot.svg", Status::Open),
    status("state:closed", "Closed", "icons/circle-check.svg", Status::Closed),
    status("state:merged", "Merged", "icons/git-merge.svg", Status::Merged),
    MenuEntry::Separator,
    MenuEntry::Heading("Participation".into()),
    who("who:everyone", "Everyone", Participation::Everyone),
    who("who:involved", "Involving me", Participation::Involved),
    who("who:review", "Review requested", Participation::ReviewRequested),
    who("who:authored", "Authored by me", Participation::Authored),
    who("who:assigned", "Assigned to me", Participation::Assigned),
  ];
  // The labels that the read items carry; the chosen one stays offered when the list no longer has it.
  let mut labels: Vec<&String> = panel.items.iter().flat_map(|item| &item.labels).chain(&panel.label).collect();
  labels.sort();
  labels.dedup();
  if !labels.is_empty() {
    let mut choices = vec![MenuEntry::choice("label:", "All labels", panel.label.is_none())];
    choices.extend(
      labels.into_iter().map(|label| MenuEntry::choice(format!("label:{label}"), label.clone(), panel.label.as_ref() == Some(label)).verbatim()),
    );
    entries.push(MenuEntry::Separator);
    entries.push(MenuEntry::Submenu { label: "Labels".into(), icon: Some("icons/tag.svg".into()), entries: choices });
  }
  Node::menu_button("filter", "icons/list-filter.svg", "Filter", entries)
}

/// The menu of what else can be done with the list.
fn more_menu(panel: &ReviewPanel) -> Node {
  let mut entries = vec![
    MenuEntry::choice("refresh", "Refresh", false).icon("icons/rotate-cw.svg"),
    MenuEntry::choice("new", new_label(panel), false).icon("icons/plus.svg"),
  ];
  if panel.provider == Some(Provider::GitHub) {
    entries.push(MenuEntry::choice("boards", "GitHub Projects", false).icon("icons/server.svg"));
  }
  Node::menu_button("more", "icons/ellipsis.svg", "More", entries)
}

/// The kinds of item with how many of each pass the filters.
fn scopes(panel: &ReviewPanel) -> Node {
  let found = panel.matching();
  let pulls = found.iter().filter(|item| item.pull.is_some()).count();
  let choice = |id: &str, label: &str, count: usize| (id.to_string(), label.to_string(), count.to_string());
  let value = match panel.scope {
    Scope::All => "all",
    Scope::Pulls => "pulls",
    Scope::Issues => "issues",
  };
  Node::segments("scope", [choice("all", "All", found.len()), choice("pulls", "PRs", pulls), choice("issues", "Issues", found.len() - pulls)], value)
}

/// The sidebar: the persistent controls above the scrolling list.
pub fn sidebar(panel: &ReviewPanel) -> Node {
  let found = rows(panel);
  let body = if !panel.error.is_empty() {
    nothing(panel)
  } else if !panel.loaded {
    Node::skeleton(3)
  } else if found.is_empty() {
    nothing(panel)
  } else {
    Node::list(found)
  };
  let mut controls = vec![
    Node::row([
      label("Code Review", TextStyle::Bold, Tone::Normal),
      Node::row([sort_menu(panel), filter_menu(panel), more_menu(panel)]).gap(Gap::None),
    ])
    .between(),
    Node::input("query").placeholder("Search or paste a pull request link").live(),
    scopes(panel),
  ];
  // The issues are still listed when only the pull requests could not be read.
  if !panel.pulls_error.is_empty() {
    controls.push(label(format!("Cannot show the pull requests. {}", panel.pulls_error), TextStyle::Small, Tone::Warning));
  }
  Node::column([Node::column(controls).gap(Gap::Small).pad(), Node::scroll("items", [body])]).gap(Gap::None)
}

/// A line that tells which names exist in the repository, under the field that takes them; nothing when none were read.
fn choices(title: &str, names: &[String]) -> Option<Node> {
  (!names.is_empty())
    .then(|| label(format!("{title}: {}", names.iter().take(30).cloned().collect::<Vec<_>>().join(", ")), TextStyle::Small, Tone::Muted))
}

/// The fields for labels, assignees and milestone of the new issue form and of the edit form, with the ids and values given.
fn meta_fields(panel: &ReviewPanel, ids: [String; 3], values: [String; 3]) -> Vec<Node> {
  let azure = panel.provider == Some(Provider::AzureDevOps);
  let [labels, people, milestone] = ids;
  let [labels_value, people_value, milestone_value] = values;
  let mut nodes = vec![
    Node::input(labels).placeholder(if azure { "Tags, separated by commas" } else { "Labels, separated by commas" }).value(labels_value),
    Node::input(people).placeholder(if azure { "Assigned to (a name or an email)" } else { "Assignees, separated by commas" }).value(people_value),
    Node::input(milestone).placeholder(if azure { "Iteration (for example Sprint 1)" } else { "Milestone (its title)" }).value(milestone_value),
  ];
  nodes.extend(choices(if azure { "Tags" } else { "Labels" }, &panel.choices.labels));
  nodes.extend(choices(if azure { "Iterations" } else { "Milestones" }, &panel.choices.milestones));
  nodes.extend(choices("People", &panel.choices.people));
  nodes
}

/// Why the token does not allow what the page offers, and the way to the accounts.
fn permission_notice(reason: &str) -> Node {
  Node::column([label(reason, TextStyle::Body, Tone::Warning), Node::row([button("accounts", "Open Accounts", ButtonStyle::Outline)])])
    .gap(Gap::Small)
}

/// The form for a new issue, with the validation error of the last try.
fn form(panel: &ReviewPanel) -> Node {
  let azure = panel.provider == Some(Provider::AzureDevOps);
  let mut children = vec![
    label(if azure { "New work item" } else { "New issue" }, TextStyle::Title, Tone::Normal),
    Node::input("title").placeholder("Title (required)").value(panel.draft.title.clone()),
    Node::input("body").placeholder("Description").lines(8).value(panel.draft.body.clone()),
  ];
  // Said above the fields, so that nothing is typed in vain.
  if let Some(reason) = panel.change_refusal(false) {
    children.insert(1, permission_notice(reason));
  }
  children.extend(meta_fields(
    panel,
    ["labels".into(), "assignees".into(), "milestone".into()],
    [panel.draft.labels.clone(), panel.draft.assignees.clone(), panel.draft.milestone.clone()],
  ));
  if azure {
    children.insert(1, Node::tabs("kind", [("Task", "Task"), ("Bug", "Bug")], panel.kind.clone()));
  }
  if !panel.form_error.is_empty() {
    children.push(label(panel.form_error.clone(), TextStyle::Body, Tone::Danger));
  }
  children.push(Node::row([button("review", "Preview", ButtonStyle::Primary), button("cancel", "Cancel", ButtonStyle::Outline)]).gap(Gap::Small));
  Node::scroll("page", [Node::column(children).gap(Gap::Large).pad()])
}

/// Exactly what will be sent, with a way back to the draft.
fn preview(panel: &ReviewPanel) -> Node {
  let draft = &panel.draft;
  let mut children = vec![
    label("Review before publishing", TextStyle::Title, Tone::Normal),
    label(draft.target.clone(), TextStyle::Body, Tone::Muted),
    label(draft.title.clone(), TextStyle::Bold, Tone::Normal),
    label(if draft.body.is_empty() { "No description provided.".to_string() } else { draft.body.clone() }, TextStyle::Body, Tone::Normal),
  ];
  // What is attached to it, one line each, when anything is.
  for (name, value) in [("Labels", &draft.labels), ("Assignees", &draft.assignees), ("Milestone", &draft.milestone)] {
    if !value.is_empty() {
      children.push(label(format!("{name}: {value}"), TextStyle::Body, Tone::Muted));
    }
  }
  if panel.provider == Some(Provider::AzureDevOps) {
    children.insert(2, label(draft.kind.clone(), TextStyle::Body, Tone::Muted));
  }
  if !panel.form_error.is_empty() {
    children.push(label(panel.form_error.clone(), TextStyle::Body, Tone::Danger));
  }
  if let Some(reason) = panel.change_refusal(false) {
    children.push(permission_notice(reason));
  }
  children.push(
    Node::row([
      button("publish", "Publish", ButtonStyle::Primary),
      button("edit", "Edit draft", ButtonStyle::Outline),
      button("cancel", "Cancel", ButtonStyle::Outline),
    ])
    .gap(Gap::Small),
  );
  Node::scroll("page", [Node::column(children).gap(Gap::Large).pad()])
}

/// The form that changes the chosen issue, starting from what it is now.
fn edit_form(panel: &ReviewPanel, issue: &crate::Issue) -> Node {
  let mut children = vec![
    label(format!("Edit #{}", issue.number), TextStyle::Title, Tone::Normal),
    Node::input(panel.edit_field("title")).placeholder("Title (required)").value(issue.title.clone()),
    Node::input(panel.edit_field("body")).placeholder("Description").lines(8).value(issue.body.clone()),
  ];
  if let Some(reason) = panel.change_refusal(false) {
    children.insert(1, permission_notice(reason));
  }
  children.extend(meta_fields(
    panel,
    [panel.edit_field("labels"), panel.edit_field("assignees"), panel.edit_field("milestone")],
    [issue.labels.join(", "), issue.assignees.join(", "), issue.milestone.clone()],
  ));
  if !panel.form_error.is_empty() {
    children.push(label(panel.form_error.clone(), TextStyle::Body, Tone::Danger));
  }
  children.push(Node::row([button("save-issue", "Save", ButtonStyle::Primary), button("cancel", "Cancel", ButtonStyle::Outline)]).gap(Gap::Small));
  Node::scroll("page", [Node::column(children).gap(Gap::Large).pad()])
}

/// "opened 4h ago by ada": who wrote it and when, as the heading of an issue or a comment says it.
fn byline(author: &str, created: &str, verb: &str) -> String {
  let when = ago(created);
  match (author.is_empty(), when.is_empty()) {
    (false, false) => format!("{author} {verb} {when}"),
    (false, true) => format!("{author} {verb}"),
    (true, false) => format!("{verb} {when}"),
    (true, true) => verb.to_string(),
  }
}

/// A text written by a person (an issue description or a comment), drawn as Markdown, or a muted note when it is empty.
fn prose(body: &str, empty: &str) -> Node {
  if body.trim().is_empty() {
    label(empty, TextStyle::Body, Tone::Muted)
  } else {
    Node::markdown(body.to_string())
  }
}

/// A comment: who wrote it and when, over its text, with a menu that changes or deletes it. Deleting asks first.
fn comment(panel: &ReviewPanel, issue: &crate::Issue, comment: &crate::Comment) -> Node {
  let mut children = vec![prose(&comment.body, "No description provided.")];
  if panel.deleting_comment.as_deref() == Some(comment.id.as_str()) {
    children.push(
      Node::row([
        label("Delete this comment?", TextStyle::Small, Tone::Danger),
        button("comment-delete-yes", "Delete", ButtonStyle::Outline),
        button("comment-delete-no", "Keep", ButtonStyle::Ghost),
      ])
      .gap(Gap::Small),
    );
  }
  Node::post(Post {
    id: format!("comment-{}", comment.id),
    author: comment.author.clone(),
    meta: byline("", &comment.created, "commented"),
    badge: if comment.author == issue.author { "Author".into() } else { String::new() },
    menu: vec![
      MenuEntry::choice(format!("comment-edit-{}", comment.id), "Edit comment", false).icon("icons/pencil.svg"),
      MenuEntry::choice(format!("comment-delete-{}", comment.id), "Delete comment", false).icon("icons/trash.svg"),
    ],
    children,
  })
}

/// The description of the item, as the first block of its conversation.
fn description(panel: &ReviewPanel, issue: &crate::Issue) -> Node {
  let mut menu = Vec::new();
  if issue.pull.is_none() {
    menu.push(MenuEntry::choice("edit-issue", "Edit", false).icon("icons/pencil.svg"));
  }
  menu.push(MenuEntry::choice("link", "Copy link", false).icon("icons/link.svg"));
  menu.push(browser_choice(panel));
  Node::post(Post {
    id: "description".into(),
    author: issue.author.clone(),
    meta: byline("", &issue.created, "opened"),
    badge: String::new(),
    menu,
    children: vec![prose(&issue.body, "No description provided.")],
  })
}

/// The words and icon that open the item on its service.
fn browser_words(panel: &ReviewPanel) -> (&'static str, &'static str) {
  if panel.provider == Some(Provider::GitHub) {
    ("Open on GitHub", "icons/github.svg")
  } else {
    ("Open in browser", "icons/external-link.svg")
  }
}

/// The menu line that opens the item on its service.
fn browser_choice(panel: &ReviewPanel) -> MenuEntry {
  let (words, icon) = browser_words(panel);
  MenuEntry::choice("browser", words, false).icon(icon)
}

/// The reason an issue is closed with, chosen before closing where the service keeps one.
fn reasons(panel: &ReviewPanel) -> Node {
  use ws_tracker::Reason;
  let choice = |id: &str, words: &str, reason: Reason| MenuEntry::choice(format!("reason:{id}"), words, panel.reason == reason);
  Node::menu_button(
    "reasons",
    "icons/chevron-down.svg",
    "Close as",
    [
      MenuEntry::Heading("Close as".into()),
      choice("completed", "Completed", Reason::Completed),
      choice("not-planned", "Not planned", Reason::NotPlanned),
      choice("duplicate", "Duplicate", Reason::Duplicate),
    ],
  )
}

/// The place to write under an item: a new comment, or the new text of the comment that is being changed, written or previewed, and
/// the buttons that send it and that close or reopen the item.
fn composer(panel: &ReviewPanel, issue: &crate::Issue) -> Node {
  let editing = panel.editing_comment.is_some();
  let tab = |id: &str, label: &str| (id.to_string(), label.to_string(), String::new());
  let field = if panel.previewing {
    Node::card([prose(&panel.comment_text, "Nothing to preview")])
  } else {
    Node::input(panel.comment_field()).placeholder("Leave a comment").lines(5).value(panel.comment_text.clone())
  };
  let mut buttons = Vec::new();
  if editing {
    buttons.push(button("comment-cancel", "Cancel", ButtonStyle::Outline));
  } else if !merged(issue) {
    let is_issue = issue.pull.is_none();
    let toggle = match (issue.open, is_issue) {
      (true, true) => "Close issue",
      (false, true) => "Reopen issue",
      (true, false) => "Close pull request",
      (false, false) => "Reopen pull request",
    };
    let icon = if issue.open { "icons/circle-check.svg" } else { "icons/circle-dot.svg" };
    buttons.push(button("toggle", toggle, ButtonStyle::Outline).icon(icon));
    if issue.open && is_issue && panel.provider.map(service).is_some_and(Service::has_close_reasons) {
      buttons.push(reasons(panel));
    }
  }
  buttons.push(button("comment", if editing { "Save comment" } else { "Comment" }, ButtonStyle::Primary));
  Node::column([
    Node::heading(if editing { "Edit comment" } else { "Add a comment" }, ""),
    Node::segments("compose", [tab("write", "Write"), tab("preview", "Preview")], if panel.previewing { "preview" } else { "write" }),
    field,
    // The empty column takes the room at the left, which puts the buttons at the right edge.
    Node::row([Node::column([]), Node::row(buttons).gap(Gap::Small)]).between(),
  ])
  .gap(Gap::Small)
}

/// The project boards that were asked for, one button each that opens it in the browser, or why they could not be read.
fn boards(found: &Result<Vec<ws_extensions::Board>, String>, about_issue: bool) -> Vec<Node> {
  let boards = match found {
    Ok(boards) => boards,
    Err(message) => return vec![label(message.clone(), TextStyle::Body, Tone::Danger)],
  };
  if boards.is_empty() {
    let none = if about_issue { "This issue is on no project." } else { "No project is linked to this repository." };
    return vec![label(none, TextStyle::Body, Tone::Muted)];
  }
  boards
    .iter()
    .map(|board| {
      let note = match (board.status.is_empty(), board.closed) {
        (false, _) => board.status.clone(),
        (true, true) => "Closed".to_string(),
        (true, false) => board.description.clone(),
      };
      Node::row([button(&format!("board-{}", board.number), &board.title, ButtonStyle::Outline), label(note, TextStyle::Small, Tone::Muted)])
        .gap(Gap::Small)
        .wrap()
    })
    .collect()
}

/// One part of the column at the right: its heading over what it says, and a line under it.
fn section(title: &str, content: Vec<Node>) -> Node {
  Node::column([Node::heading(title, ""), Node::column(content).gap(Gap::Small).pad(), Node::divider()]).gap(Gap::None)
}

/// A line that says a part of the column has nothing.
fn none(text: &str) -> Vec<Node> {
  vec![label(text, TextStyle::Small, Tone::Muted)]
}

/// Names one under another, or `empty` when there are none.
fn people(names: &[String], empty: &str) -> Vec<Node> {
  if names.is_empty() {
    none(empty)
  } else {
    names.iter().map(|name| Node::text(name.clone())).collect()
  }
}

/// The author of the item and everyone who commented, each once, in the order they joined.
fn participants(panel: &ReviewPanel, issue: &crate::Issue) -> Vec<String> {
  let mut names: Vec<String> = Vec::new();
  for name in std::iter::once(&issue.author).chain(panel.comments.iter().map(|comment| &comment.author)) {
    if !name.is_empty() && !names.contains(name) {
      names.push(name.clone());
    }
  }
  names
}

/// A line of the list of actions: an icon and words at the left edge.
fn action(id: &str, words: &str, icon: &str) -> Node {
  Node::row([button(id, words, ButtonStyle::Ghost).icon(icon)])
}

/// What can be done with the item. An issue can be edited, locked and deleted while the service allows it; deleting asks for a
/// second press.
fn actions(panel: &ReviewPanel, issue: &crate::Issue) -> Node {
  let pinned = panel.pinned.contains(&key(issue));
  let (browser, browser_icon) = browser_words(panel);
  let mut rows = vec![
    action("pin", if pinned { "Unpin" } else { "Pin" }, if pinned { "icons/pin-off.svg" } else { "icons/pin.svg" }),
    action("link", "Copy link", "icons/link.svg"),
    action("browser", browser, browser_icon),
  ];
  if issue.pull.is_none() {
    let service = panel.provider.map(service);
    rows.push(action("edit-issue", "Edit", "icons/pencil.svg"));
    if service.is_some_and(Service::can_lock) {
      rows.push(action("lock", if issue.locked { "Unlock conversation" } else { "Lock conversation" }, "icons/lock.svg"));
    }
    if service.is_some_and(Service::can_delete) {
      if panel.confirm_delete {
        rows.push(label("Delete for good?", TextStyle::Body, Tone::Danger));
        rows
          .push(Node::row([button("delete-yes", "Delete", ButtonStyle::Primary), button("delete-no", "Keep", ButtonStyle::Outline)]).gap(Gap::Small));
      } else {
        rows.push(action("delete", "Delete", "icons/trash.svg"));
      }
    }
  }
  Node::column(rows).gap(Gap::Small).pad()
}

/// What stands at the right of the chosen item, in view while its text scrolls: who it is with, how it is marked, the projects it
/// is on, who took part and what can be done with it.
fn side(panel: &ReviewPanel, issue: &crate::Issue) -> Node {
  let labels = if issue.labels.is_empty() {
    none("No labels")
  } else {
    vec![Node::row(issue.labels.iter().map(|tag| Node::badge(tag.clone()).tone(Tone::Accent))).gap(Gap::Small).wrap()]
  };
  let mut children = vec![section("Assignees", people(&issue.assignees, "No one assigned")), section("Labels", labels)];
  if !issue.kind.is_empty() {
    children.push(section("Type", vec![Node::text(issue.kind.clone())]));
  }
  if let Some(pull) = &issue.pull {
    children.push(section("Reviewers", people(&pull.reviewers, "No reviewers")));
    children.push(section("Branches", vec![Node::text(format!("{} → {}", pull.source, pull.target))]));
  }
  let milestone = if issue.milestone.is_empty() { none("No milestone") } else { vec![Node::text(issue.milestone.clone())] };
  children.push(section("Milestone", milestone));
  // Only GitHub has project boards, and they are read when asked for.
  if issue.pull.is_none() && panel.provider == Some(Provider::GitHub) {
    let found = match &panel.boards {
      Some(found) => boards(found, true),
      None => vec![action("boards", "Show projects", "icons/server.svg")],
    };
    children.push(section("Projects", found));
  }
  children.push(section("Participants", people(&participants(panel, issue), "No one yet")));
  children.push(actions(panel, issue));
  Node::scroll(format!("side-{}", key(issue)), [Node::column(children).gap(Gap::None)])
}

/// The button that hands the item to an agent. It asks first, because it leaves the review for a new conversation.
fn agent_button(issue: &crate::Issue) -> Node {
  let description = if issue.pull.is_some() {
    "A new conversation opens with this pull request in its message box."
  } else {
    "A new conversation opens with this issue in its message box."
  };
  icon_button("start", "icons/bot.svg", "Send to agent").ask("Send to agent?", description, "Send to agent")
}

/// The chosen item from the top: its title and state, then its description and the conversation under it.
fn conversation(panel: &ReviewPanel, issue: &crate::Issue) -> Vec<Node> {
  let azure = panel.provider == Some(Provider::AzureDevOps);
  let state_text = if merged(issue) {
    "Merged".to_string()
  } else if issue.pull.as_ref().is_some_and(|pull| pull.draft) && issue.open {
    "Draft".to_string()
  } else if issue.open {
    "Opened".to_string()
  } else if azure || issue.state_reason.is_empty() {
    "Closed".to_string()
  } else {
    // GitHub says why: completed, not_planned, duplicate.
    format!("Closed as {}", issue.state_reason.replace('_', " "))
  };
  let mut state = vec![Node::Badge { text: state_text, tone: mark(issue).1 }];
  if issue.locked {
    state.push(Node::badge("Locked").tone(Tone::Warning));
  }
  state.push(label(panel.repository_name.clone(), TextStyle::Body, Tone::Muted));
  let mut children = vec![Node::title(issue.title.clone(), format!("#{}", issue.number))];
  // The agent button stands at the right of the state, where it is in view as soon as the item opens.
  children.push(Node::row([Node::row(state).gap(Gap::Small).wrap(), agent_button(issue)]).between());
  // Before the text and everything that can be done with it.
  if let Some(reason) = panel.change_refusal(issue.pull.is_some()) {
    children.push(permission_notice(reason));
  }
  children.push(description(panel, issue));

  // The conversation: every comment in order, or why they could not be read.
  if !panel.comments.is_empty() {
    children.push(Node::heading("Comments", panel.comments.len().to_string()));
    children.extend(panel.comments.iter().map(|item| comment(panel, issue, item)));
  }
  if !panel.comments_error.is_empty() {
    children.push(label(format!("Cannot show the comments. {}", panel.comments_error), TextStyle::Body, Tone::Danger));
  }
  children.push(Node::divider());
  children.push(composer(panel, issue));
  children
}

/// The page of the chosen item: its scrolling conversation, and at its right what describes the item and can be done with it.
fn review(panel: &ReviewPanel, issue: &crate::Issue) -> Node {
  Node::split(Node::scroll(format!("detail-{}", key(issue)), [Node::reading(conversation(panel, issue))]), side(panel, issue))
}

/// The form, its preview, the chosen item or the hint to choose one, for the main area.
pub fn page(panel: &ReviewPanel) -> Option<Node> {
  if panel.composing {
    return Some(if panel.reviewing { preview(panel) } else { form(panel) });
  }
  let Some(issue) = panel.selected.as_ref() else {
    // The repository's boards, asked for from the list.
    let Some(found) = panel.boards.as_ref() else {
      return Some(Node::column([
        Node::empty("Select a pull request or issue", "Choose one in the sidebar to review it.").icon("icons/git-pull-request.svg")
      ]));
    };
    let mut children =
      vec![Node::row([label("Projects", TextStyle::Title, Tone::Normal), icon_button("boards-close", "icons/x.svg", "Close")]).between()];
    children.extend(boards(found, false));
    return Some(Node::scroll("page", [Node::column(children).gap(Gap::Large).pad()]));
  };
  if panel.editing {
    return Some(edit_form(panel, issue));
  }
  Some(review(panel, issue))
}
