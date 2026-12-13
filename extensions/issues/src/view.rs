//! What the Issues panel shows: the list in the sidebar, and an issue or the form for a new one in the main area.

use crate::{Filter, IssuesPanel};
use ws_extensions::{ago, ButtonStyle, Gap, Node, Provider, TextStyle, Tone, NOT_TRUSTED};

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

/// The rows of the issues that match the filter field, with identities tied to the issue numbers.
fn rows(panel: &IssuesPanel) -> Vec<Node> {
  let query = panel.query.to_lowercase();
  panel
    .issues
    .iter()
    .filter(|issue| {
      query.is_empty()
        || issue.title.to_lowercase().contains(&query)
        || format!("#{}", issue.number).contains(&query)
        || issue.author.to_lowercase().contains(&query)
    })
    .map(|issue| {
      Node::item(format!("issue-{}", issue.number), issue.title.clone())
        .subtitle(meta(issue))
        .icon(if issue.open { "icons/circle-dot.svg" } else { "icons/circle-check.svg" })
        .tone(if issue.open { Tone::Success } else { Tone::Accent })
        .selected(panel.selected.as_ref().is_some_and(|selected| selected.number == issue.number))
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
    if panel.error.contains("the token lacks a permission") || panel.error.contains("rejected the token") {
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
      Node::empty("No match", format!("Nothing in the list has \"{}\" in its title, number or author.", panel.query)).icon("icons/circle-dot.svg")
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
      Node::row([icon_button("new", "icons/plus.svg", new_label(panel)), icon_button("refresh", "icons/refresh-cw.svg", "Refresh")]).gap(Gap::Small),
    ])
    .between()])
    .gap(Gap::Small)
    .pad(),
    Node::tabs("filter", [("open", "Open"), ("closed", "Closed")], panel.filter.state()),
    Node::column([Node::input("query").placeholder(if azure { "Filter work items" } else { "Filter issues" }).live()]).gap(Gap::Small).pad(),
    Node::divider(),
    Node::scroll("issues", [body]),
  ])
  .gap(Gap::None)
}

/// The form for a new issue, with the validation error of the last try.
fn form(panel: &IssuesPanel) -> Node {
  let azure = panel.provider == Some(Provider::AzureDevOps);
  let mut children = vec![
    label(if azure { "New work item" } else { "New issue" }, TextStyle::Title, Tone::Normal),
    Node::input("title").placeholder("Title (required)").value(panel.draft.title.clone()),
    Node::input("body").placeholder("Description").lines(8).value(panel.draft.body.clone()),
  ];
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

/// A comment: who wrote it and when, over its text.
fn comment(comment: &crate::Comment) -> Node {
  Node::column([
    label(byline(&comment.author, &comment.created, "commented"), TextStyle::Small, Tone::Muted),
    prose(&comment.body, "No description provided."),
    Node::divider(),
  ])
  .gap(Gap::Small)
}

/// The form, its preview or the chosen issue, for the main area.
pub fn page(panel: &IssuesPanel) -> Option<Node> {
  if panel.composing {
    return Some(if panel.reviewing { preview(panel) } else { form(panel) });
  }
  let issue = panel.selected.as_ref()?;
  let azure = panel.provider == Some(Provider::AzureDevOps);
  let state = Node::Badge { text: if issue.open { "Open" } else { "Closed" }.into(), tone: if issue.open { Tone::Success } else { Tone::Accent } };
  let comments = match issue.comments {
    0 => "No comments".to_string(),
    1 => "1 comment".to_string(),
    count => format!("{count} comments"),
  };
  let tags = issue.labels.iter().map(|tag| Node::badge(tag.clone()).tone(Tone::Accent)).collect();
  let people = issue.assignees.iter().map(|name| label(name.clone(), TextStyle::Body, Tone::Normal)).collect();
  let milestone = if issue.milestone.is_empty() { Vec::new() } else { vec![Node::badge(issue.milestone.clone())] };

  // The header: the title with its number, then the state next to who opened it, like the page of the service.
  let mut children = vec![
    Node::row([
      Node::row([label(issue.title.clone(), TextStyle::Title, Tone::Normal), label(format!("#{}", issue.number), TextStyle::Title, Tone::Muted)])
        .gap(Gap::Small)
        .wrap(),
      icon_button("close", "icons/x.svg", "Close"),
    ])
    .between(),
    Node::row([state, label(format!("{} · {comments}", byline(&issue.author, &issue.created, "opened")), TextStyle::Body, Tone::Muted)])
      .gap(Gap::Small)
      .wrap(),
    Node::row([
      button("toggle", if issue.open { "Close issue" } else { "Reopen issue" }, ButtonStyle::Outline),
      button("browser", "Open in browser", ButtonStyle::Outline),
    ])
    .gap(Gap::Small),
    Node::divider(),
    // The side information of the service's page, stacked under the header in a narrow main area.
    Node::row([
      side("Assignees", people, "No one"),
      side("Labels", tags, "None yet"),
      side(if azure { "Iteration" } else { "Milestone" }, milestone, "No milestone"),
    ])
    .gap(Gap::Large)
    .wrap(),
    Node::divider(),
    Node::heading("Description", ""),
    prose(&issue.body, "No description provided."),
  ];

  // The conversation: every comment in order, or why they could not be read.
  if !panel.comments.is_empty() || !panel.comments_error.is_empty() {
    children.push(Node::heading("Comments", panel.comments.len().to_string()));
    children.extend(panel.comments.iter().map(comment));
    if !panel.comments_error.is_empty() {
      children.push(label(format!("Cannot show the comments. {}", panel.comments_error), TextStyle::Body, Tone::Danger));
    }
  }
  Some(Node::scroll("page", [Node::column(children).gap(Gap::Large).pad()]))
}
