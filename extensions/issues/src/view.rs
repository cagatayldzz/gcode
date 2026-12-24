//! What the Issues panel shows: the list in the sidebar, and an issue or the form for a new one in the main area.

use crate::{Filter, IssuesPanel};
use ws_extensions::{ago, ButtonStyle, Gap, ItemAction, Node, Provider, TextStyle, Tone, NOT_TRUSTED};
use ws_tracker::Service;

/// The word for what the list holds on the open project's service.
fn noun(panel: &IssuesPanel) -> &'static str {
  if panel.provider == Some(Provider::AzureDevOps) {
    "work items"
  } else {
    "issues"
  }
}

/// The label of the button that starts a new one.
fn new_label(panel: &IssuesPanel) -> &'static str {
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

/// The second line of a row: number, author, age and comments.
fn meta(issue: &crate::Issue) -> String {
  let mut text = format!("#{}", issue.number);
  if !issue.author.is_empty() {
    text += &format!(" · {}", issue.author);
  }
  let when = ago(&issue.created);
  if !when.is_empty() {
    text += &format!(" · opened {when}");
  }
  match issue.comments {
    0 => {}
    1 => text += " · 1 comment",
    count => text += &format!(" · {count} comments"),
  }
  text
}

/// The actions in the context menu of a row: close or reopen, open in the browser, and delete where the service allows it.
fn row_menu(panel: &IssuesPanel, issue: &crate::Issue) -> Vec<ItemAction> {
  let mut actions = vec![
    ItemAction::new("toggle", if issue.open { "Close" } else { "Reopen" }).icon(if issue.open {
      "icons/circle-check.svg"
    } else {
      "icons/circle-dot.svg"
    }),
    ItemAction::new("browser", "Open in browser"),
  ];
  if panel.provider.is_some_and(can_delete) {
    actions.push(ItemAction::new("delete", "Delete").icon("icons/trash.svg").confirm(
      format!("Delete #{}?", issue.number),
      format!("\"{}\" is deleted for good. This cannot be undone.", issue.title),
      "Delete",
    ));
  }
  actions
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

/// The rows of the issues that match the filter field (words, and `label:`, `assignee:`, `author:`, `milestone:` filters), with
/// identities tied to the issue numbers.
fn rows(panel: &IssuesPanel) -> Vec<Node> {
  panel
    .issues
    .iter()
    .filter(|issue| ws_tracker::matches(issue, &panel.query))
    .map(|issue| {
      Node::item(format!("issue-{}", issue.number), issue.title.clone())
        .subtitle(meta(issue))
        .icon(if issue.open { "icons/circle-dot.svg" } else { "icons/circle-check.svg" })
        .tone(if issue.open { Tone::Success } else { Tone::Accent })
        .selected(panel.selected.as_ref().is_some_and(|selected| selected.number == issue.number))
        .menu(row_menu(panel, issue))
    })
    .collect()
}

/// What the list says when it has nothing to list: what it means and what to do about it.
fn nothing(panel: &IssuesPanel) -> Node {
  let noun = noun(panel);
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
            "The token of your account cannot read the {noun} of this repository. If the repository is private, give the token access to it and the Issues permission (Read and write for a fine-grained token, or the `repo` scope for a classic one). {}",
            panel.error
          ),
        )
        .icon("icons/info.svg"),
        Node::row([button("accounts", "Open Accounts", ButtonStyle::Primary)]).center(),
      ])
      .gap(Gap::None);
    }
    return Node::column([Node::empty(format!("Cannot show the {noun}"), panel.error.clone()).icon("icons/info.svg")]).gap(Gap::None);
  }
  if !panel.query.is_empty() {
    return Node::column([
      Node::empty("No match", format!("Nothing in the list matches \"{}\". Words look in the title, number, author and text; label:NAME, assignee:NAME, author:NAME and milestone:NAME narrow it down.", panel.query)).icon("icons/circle-dot.svg")
    ])
    .gap(Gap::None);
  }
  if panel.filter == Filter::Open {
    return Node::column([
      Node::empty(format!("No open {noun}"), "Everything is done, or nothing was opened yet.").icon("icons/circle-dot.svg"),
      Node::row([button("new", new_label(panel), ButtonStyle::Primary)]).center(),
    ])
    .gap(Gap::None);
  }
  Node::column([Node::empty(format!("No closed {noun}"), "What is closed shows up here.").icon("icons/circle-check.svg")]).gap(Gap::None)
}

/// The sidebar: the persistent controls above the scrolling list.
pub fn sidebar(panel: &IssuesPanel) -> Node {
  let found = rows(panel);
  let azure = panel.provider == Some(Provider::AzureDevOps);
  let body = if !panel.error.is_empty() {
    nothing(panel)
  } else if !panel.loaded {
    Node::skeleton(3)
  } else if found.is_empty() {
    nothing(panel)
  } else {
    Node::list(found)
  };
  Node::column([
    Node::column([Node::row([
      label(if azure { "Work items" } else { "Issues" }, TextStyle::Bold, Tone::Normal),
      Node::row(
        [
          (panel.provider == Some(Provider::GitHub)).then(|| icon_button("boards", "icons/server.svg", "GitHub Projects")),
          Some(icon_button("new", "icons/plus.svg", new_label(panel))),
          Some(icon_button("refresh", "icons/rotate-cw.svg", "Refresh").disabled(panel.loading)),
        ]
        .into_iter()
        .flatten(),
      )
      .gap(Gap::None),
    ])
    .between()])
    .gap(Gap::Small)
    .pad(),
    Node::tabs("filter", [("open", "Open"), ("closed", "Closed")], panel.filter.state()),
    Node::column([Node::input("query")
      .placeholder(if azure { "Filter work items (label:bug assignee:ada)" } else { "Filter issues (label:bug assignee:ada)" })
      .live()])
    .gap(Gap::Small)
    .pad(),
    Node::divider(),
    Node::scroll("issues", [body]),
  ])
  .gap(Gap::None)
}

/// A line that tells which names exist in the repository, under the field that takes them; nothing when none were read.
fn choices(title: &str, names: &[String]) -> Option<Node> {
  (!names.is_empty())
    .then(|| label(format!("{title}: {}", names.iter().take(30).cloned().collect::<Vec<_>>().join(", ")), TextStyle::Small, Tone::Muted))
}

/// The fields for labels, assignees and milestone of the new issue form and of the edit form, with the ids and values given.
fn meta_fields(panel: &IssuesPanel, ids: [String; 3], values: [String; 3]) -> Vec<Node> {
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

/// The form for a new issue, with the validation error of the last try.
fn form(panel: &IssuesPanel) -> Node {
  let azure = panel.provider == Some(Provider::AzureDevOps);
  let mut children = vec![
    label(if azure { "New work item" } else { "New issue" }, TextStyle::Title, Tone::Normal),
    Node::input("title").placeholder("Title (required)").value(panel.draft.title.clone()),
    Node::input("body").placeholder("Description").lines(8).value(panel.draft.body.clone()),
  ];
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
fn preview(panel: &IssuesPanel) -> Node {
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
fn edit_form(panel: &IssuesPanel, issue: &crate::Issue) -> Node {
  let mut children = vec![
    label(format!("Edit #{}", issue.number), TextStyle::Title, Tone::Normal),
    Node::input(panel.edit_field("title")).placeholder("Title (required)").value(issue.title.clone()),
    Node::input(panel.edit_field("body")).placeholder("Description").lines(8).value(issue.body.clone()),
  ];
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

/// One block of the side information of an issue (labels, assignees, milestone): a small heading over its values, or over "None".
fn side(title: &str, values: Vec<Node>, none: &str) -> Node {
  let body = if values.is_empty() { label(none, TextStyle::Small, Tone::Muted) } else { Node::row(values).gap(Gap::Small).wrap() };
  Node::column([label(title, TextStyle::Bold, Tone::Muted), body]).gap(Gap::Small)
}

/// A text written by a person (an issue description or a comment), drawn as Markdown, or a muted note when it is empty.
fn prose(body: &str, empty: &str) -> Node {
  if body.trim().is_empty() {
    label(empty, TextStyle::Body, Tone::Muted)
  } else {
    Node::markdown(body.to_string())
  }
}

/// A comment: who wrote it and when, over its text, with the buttons that change or delete it. Deleting asks first.
fn comment(panel: &IssuesPanel, comment: &crate::Comment) -> Node {
  let asking = panel.deleting_comment.as_deref() == Some(comment.id.as_str());
  let actions = if asking {
    Node::row([
      label("Delete this comment?", TextStyle::Small, Tone::Danger),
      button("comment-delete-yes", "Delete", ButtonStyle::Outline),
      button("comment-delete-no", "Keep", ButtonStyle::Ghost),
    ])
  } else {
    Node::row([
      icon_button(&format!("comment-edit-{}", comment.id), "icons/pencil.svg", "Edit comment"),
      icon_button(&format!("comment-delete-{}", comment.id), "icons/trash.svg", "Delete comment"),
    ])
  };
  Node::column([
    Node::row([label(byline(&comment.author, &comment.created, "commented"), TextStyle::Small, Tone::Muted), actions.gap(Gap::Small)]).between(),
    prose(&comment.body, "No description provided."),
    Node::divider(),
  ])
  .gap(Gap::Small)
}

/// The place to write under an issue: a new comment, or the new text of the comment that is being changed, and the buttons that send it.
fn composer(panel: &IssuesPanel, issue: &crate::Issue) -> Node {
  let editing = panel.editing_comment.is_some();
  let mut buttons = vec![button("comment", if editing { "Save comment" } else { "Comment" }, ButtonStyle::Primary)];
  if editing {
    buttons.push(button("comment-cancel", "Cancel", ButtonStyle::Outline));
  } else {
    // Closing and reopening can carry the comment, as `gh issue close --comment` does.
    buttons.push(button("toggle-comment", if issue.open { "Close with comment" } else { "Reopen with comment" }, ButtonStyle::Outline));
  }
  Node::column([
    Node::heading(if editing { "Edit comment" } else { "Add a comment" }, ""),
    Node::input(panel.comment_field()).placeholder("Leave a comment").lines(5).value(panel.comment_text.clone()),
    Node::row(buttons).gap(Gap::Small).wrap(),
  ])
  .gap(Gap::Small)
}

/// The buttons under the title of an issue: edit, close or reopen (with the reason, where the service keeps one), lock, delete and the
/// page of the service. Deleting asks for a second press.
fn actions(panel: &IssuesPanel, issue: &crate::Issue) -> Node {
  let service = panel.provider.map(service);
  let mut row = vec![
    button("edit-issue", "Edit", ButtonStyle::Outline),
    button("toggle", if issue.open { "Close issue" } else { "Reopen issue" }, ButtonStyle::Outline),
  ];
  if service.is_some_and(Service::can_lock) {
    row.push(button("lock", if issue.locked { "Unlock conversation" } else { "Lock conversation" }, ButtonStyle::Outline));
  }
  row.push(button("start", "Start conversation", ButtonStyle::Primary));
  row.push(button("browser", "Open in browser", ButtonStyle::Outline));
  if panel.provider == Some(Provider::GitHub) {
    row.push(button("boards", "Show projects", ButtonStyle::Outline));
  }
  if service.is_some_and(Service::can_delete) {
    if panel.confirm_delete {
      row.push(label("Delete for good?", TextStyle::Body, Tone::Danger));
      row.push(button("delete-yes", "Delete", ButtonStyle::Primary));
      row.push(button("delete-no", "Keep", ButtonStyle::Outline));
    } else {
      row.push(button("delete", "Delete", ButtonStyle::Ghost));
    }
  }
  let mut nodes = vec![Node::row(row).gap(Gap::Small).wrap()];
  // The reason is chosen before closing; a closed issue shows the one it has.
  if issue.open && service.is_some_and(Service::has_close_reasons) {
    let value = match panel.reason {
      ws_tracker::Reason::Completed => "completed",
      ws_tracker::Reason::NotPlanned => "not-planned",
      ws_tracker::Reason::Duplicate => "duplicate",
    };
    nodes.push(
      Node::row([
        label("Close as", TextStyle::Small, Tone::Muted),
        Node::tabs("reason", [("completed", "Completed"), ("not-planned", "Not planned"), ("duplicate", "Duplicate")], value),
      ])
      .gap(Gap::Small),
    );
  }
  Node::column(nodes).gap(Gap::Small)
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

/// The form, its preview or the chosen issue, for the main area.
pub fn page(panel: &IssuesPanel) -> Option<Node> {
  if panel.composing {
    return Some(if panel.reviewing { preview(panel) } else { form(panel) });
  }
  let Some(issue) = panel.selected.as_ref() else {
    // The repository's boards, asked for from the list.
    let found = panel.boards.as_ref()?;
    let mut children =
      vec![Node::row([label("Projects", TextStyle::Title, Tone::Normal), icon_button("boards-close", "icons/x.svg", "Close")]).between()];
    children.extend(boards(found, false));
    return Some(Node::scroll("page", [Node::column(children).gap(Gap::Large).pad()]));
  };
  if panel.editing {
    return Some(edit_form(panel, issue));
  }
  let azure = panel.provider == Some(Provider::AzureDevOps);
  let state_text = if issue.open {
    "Open".to_string()
  } else if azure || issue.state_reason.is_empty() {
    "Closed".to_string()
  } else {
    // GitHub says why: completed, not_planned, duplicate.
    format!("Closed as {}", issue.state_reason.replace('_', " "))
  };
  let state = Node::Badge { text: state_text, tone: if issue.open { Tone::Success } else { Tone::Accent } };
  let comments = match issue.comments {
    0 => "No comments".to_string(),
    1 => "1 comment".to_string(),
    count => format!("{count} comments"),
  };
  let tags = issue.labels.iter().map(|tag| Node::badge(tag.clone()).tone(Tone::Accent)).collect();
  let people = issue.assignees.iter().map(|name| label(name.clone(), TextStyle::Body, Tone::Normal)).collect();
  let milestone = if issue.milestone.is_empty() { Vec::new() } else { vec![Node::badge(issue.milestone.clone())] };

  // The header: the title with its number, then the state next to who opened it, like the page of the service.
  let mut headline = vec![state];
  if !issue.kind.is_empty() {
    headline.push(Node::badge(issue.kind.clone()));
  }
  if issue.locked {
    headline.push(Node::badge("Locked").tone(Tone::Warning));
  }
  headline.push(label(format!("{} · {comments}", byline(&issue.author, &issue.created, "opened")), TextStyle::Body, Tone::Muted));
  let mut children = vec![
    Node::row([
      Node::row([label(issue.title.clone(), TextStyle::Title, Tone::Normal), label(format!("#{}", issue.number), TextStyle::Title, Tone::Muted)])
        .gap(Gap::Small)
        .wrap(),
      icon_button("close", "icons/x.svg", "Close"),
    ])
    .between(),
    Node::row(headline).gap(Gap::Small).wrap(),
    actions(panel, issue),
    Node::divider(),
    // The side information of the service's page, stacked under the header in a narrow main area.
    Node::row([
      side(if azure { "Assigned to" } else { "Assignees" }, people, "No one"),
      side(if azure { "Tags" } else { "Labels" }, tags, "None yet"),
      side(if azure { "Iteration" } else { "Milestone" }, milestone, "No milestone"),
    ])
    .gap(Gap::Large)
    .wrap(),
    Node::divider(),
    Node::heading("Description", ""),
    prose(&issue.body, "No description provided."),
  ];

  if let Some(found) = &panel.boards {
    children.push(Node::heading("Projects", ""));
    children.extend(boards(found, true));
  }

  // The conversation: every comment in order, or why they could not be read.
  if !panel.comments.is_empty() || !panel.comments_error.is_empty() {
    children.push(Node::heading("Comments", panel.comments.len().to_string()));
    children.extend(panel.comments.iter().map(|item| comment(panel, item)));
    if !panel.comments_error.is_empty() {
      children.push(label(format!("Cannot show the comments. {}", panel.comments_error), TextStyle::Body, Tone::Danger));
    }
  }
  children.push(composer(panel, issue));
  Some(Node::scroll("page", [Node::column(children).gap(Gap::Large).pad()]))
}
