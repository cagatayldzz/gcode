//! What the Code Review panel shows: the list in the sidebar, and in the main area the chosen pull request or issue, or the form for
//! a new issue.

use crate::{key, Order, Participation, ReviewPanel, Scope, Status};
use ws_extensions::{ago, ButtonStyle, Entry, Gap, ItemAction, MenuEntry, Moment, Node, Provider, TextStyle, Tone, NOT_TRUSTED};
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

/// The form for a new issue, with the validation error of the last try.
fn form(panel: &ReviewPanel) -> Node {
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

/// A comment: who wrote it and when, over its text, with the buttons that change or delete it. Deleting asks first.
fn comment(panel: &ReviewPanel, comment: &crate::Comment) -> Node {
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
fn composer(panel: &ReviewPanel, issue: &crate::Issue) -> Node {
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

/// The buttons that change the item: an issue can be edited, closed with a reason, locked and deleted; a pull request can be closed and
/// opened again while it is not merged. Deleting asks for a second press.
fn actions(panel: &ReviewPanel, issue: &crate::Issue) -> Option<Node> {
  if merged(issue) {
    return None;
  }
  let is_issue = issue.pull.is_none();
  let service = panel.provider.map(service).filter(|_| is_issue);
  let mut row = Vec::new();
  if is_issue {
    row.push(button("edit-issue", "Edit", ButtonStyle::Outline));
  }
  let toggle = match (issue.open, is_issue) {
    (true, true) => "Close issue",
    (false, true) => "Reopen issue",
    (true, false) => "Close pull request",
    (false, false) => "Reopen pull request",
  };
  row.push(button("toggle", toggle, ButtonStyle::Outline));
  if service.is_some_and(Service::can_lock) {
    row.push(button("lock", if issue.locked { "Unlock conversation" } else { "Lock conversation" }, ButtonStyle::Outline));
  }
  if is_issue && panel.provider == Some(Provider::GitHub) {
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
  let mut nodes = vec![Node::column(row).gap(Gap::Small)];
  // The reason is chosen before closing.
  if issue.open && service.is_some_and(Service::has_close_reasons) {
    let value = match panel.reason {
      ws_tracker::Reason::Completed => "completed",
      ws_tracker::Reason::NotPlanned => "not-planned",
      ws_tracker::Reason::Duplicate => "duplicate",
    };
    nodes.push(
      Node::column([
        label("Close as", TextStyle::Small, Tone::Muted),
        Node::tabs("reason", [("completed", "Completed"), ("not-planned", "Not planned"), ("duplicate", "Duplicate")], value),
      ])
      .gap(Gap::Small),
    );
  }
  Some(Node::column(nodes).gap(Gap::Small))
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

/// Who the item is with and how it is marked, one line each in a card.
fn facts(issue: &crate::Issue) -> Node {
  let mut lines = vec![if issue.assignees.is_empty() {
    label("No one assigned", TextStyle::Body, Tone::Muted)
  } else {
    label(format!("Assigned to {}", issue.assignees.join(", ")), TextStyle::Body, Tone::Normal)
  }];
  lines.push(if issue.labels.is_empty() {
    label("No labels", TextStyle::Body, Tone::Muted)
  } else {
    Node::row(issue.labels.iter().map(|tag| Node::badge(tag.clone()).tone(Tone::Accent))).gap(Gap::Small).wrap()
  });
  if !issue.milestone.is_empty() {
    lines.push(label(format!("Milestone: {}", issue.milestone), TextStyle::Body, Tone::Normal));
  }
  if let Some(pull) = &issue.pull {
    lines.push(label(format!("{} → {}", pull.source, pull.target), TextStyle::Body, Tone::Normal));
    if !pull.reviewers.is_empty() {
      lines.push(label(format!("Review requested from {}", pull.reviewers.join(", ")), TextStyle::Body, Tone::Normal));
    }
  }
  Node::card(lines)
}

/// What stands at the right of the chosen item, in view while its text scrolls: who it is with and how it is marked, what can be done
/// with it and the projects it is on.
fn side(panel: &ReviewPanel, issue: &crate::Issue) -> Node {
  let mut children = vec![facts(issue)];
  children.extend(actions(panel, issue));
  if let Some(found) = &panel.boards {
    children.push(Node::heading("Projects", ""));
    children.extend(boards(found, true));
  }
  Node::scroll(format!("side-{}", key(issue)), [Node::column(children).pad()])
}

/// The summary of the chosen item: its state, title, text and the conversation under it.
fn summary(panel: &ReviewPanel, issue: &crate::Issue) -> Vec<Node> {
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
  let mut headline = vec![Node::Badge { text: state_text, tone: mark(issue).1 }];
  if !issue.kind.is_empty() {
    headline.push(Node::badge(issue.kind.clone()));
  }
  if issue.locked {
    headline.push(Node::badge("Locked").tone(Tone::Warning));
  }
  headline.push(label(format!("{} #{}", panel.repository_name, issue.number), TextStyle::Body, Tone::Muted));
  let mut children = vec![
    Node::row(headline).gap(Gap::Small).wrap(),
    label(issue.title.clone(), TextStyle::Title, Tone::Normal),
    label(byline(&issue.author, &issue.created, "opened"), TextStyle::Body, Tone::Muted),
  ];
  children.push(prose(&issue.body, "No description provided."));

  // The conversation: every comment in order, or why they could not be read.
  children.push(Node::divider());
  if !panel.comments.is_empty() {
    children.push(Node::heading("Comments", panel.comments.len().to_string()));
    children.extend(panel.comments.iter().map(|item| comment(panel, item)));
  }
  if !panel.comments_error.is_empty() {
    children.push(label(format!("Cannot show the comments. {}", panel.comments_error), TextStyle::Body, Tone::Danger));
  }
  children.push(composer(panel, issue));
  children
}

/// The first part of a comment, as the timeline quotes it.
fn excerpt(text: &str) -> String {
  const LIMIT: usize = 300;
  let mut short: String = text.trim().chars().take(LIMIT).collect();
  if text.trim().chars().count() > LIMIT {
    short.push('…');
  }
  short
}

/// What happened to the chosen item, from its opening through the comments to its end.
fn timeline(panel: &ReviewPanel, issue: &crate::Issue) -> Vec<Node> {
  let noun = if issue.pull.is_some() { "pull request" } else { "issue" };
  let mut moments = vec![Moment { title: format!("{} opened this {noun}", issue.author), when: ago(&issue.created), text: String::new() }];
  moments.extend(panel.comments.iter().map(|comment| Moment {
    title: format!("{} commented", comment.author),
    when: ago(&comment.created),
    text: excerpt(&comment.body),
  }));
  if !issue.open {
    let end = if merged(issue) { "merged" } else { "closed" };
    moments.push(Moment { title: format!("This {noun} was {end}"), when: ago(&issue.closed), text: String::new() });
  }
  let title = Node::row([Node::text(issue.title.clone()).style(TextStyle::Bold), Node::badge(format!("#{}", issue.number))]);
  vec![title.gap(Gap::Small).wrap(), Node::timeline(moments)]
}

/// The page of the chosen item: its two views and its buttons above, then the scrolling view with the field that asks an agent about it,
/// and at their right what describes the item.
fn review(panel: &ReviewPanel, issue: &crate::Issue) -> Node {
  let pinned = panel.pinned.contains(&key(issue));
  let tab = |id: &str, label: &str| (id.to_string(), label.to_string(), String::new());
  let value = if panel.timeline { "timeline" } else { "summary" };
  let github = panel.provider == Some(Provider::GitHub);
  let header = Node::row([
    Node::segments("page", [tab("summary", "Summary"), tab("timeline", "Timeline")], value),
    Node::row([
      icon_button("pin", if pinned { "icons/pin-off.svg" } else { "icons/pin.svg" }, if pinned { "Unpin" } else { "Pin" }),
      icon_button("link", "icons/link.svg", "Copy link"),
      icon_button(
        "browser",
        if github { "icons/github.svg" } else { "icons/external-link.svg" },
        if github { "Open on GitHub" } else { "Open in browser" },
      ),
      button("start", "Send to agent", ButtonStyle::Outline).icon("icons/bot.svg"),
    ])
    .gap(Gap::Small),
  ])
  .between();
  let children = if panel.timeline { timeline(panel, issue) } else { summary(panel, issue) };
  let ask = if issue.pull.is_some() { "Ask about this pull request" } else { "Ask about this issue" };
  Node::column([
    Node::column([header]).pad(),
    Node::divider(),
    Node::split(
      Node::column([
        Node::scroll(format!("detail-{}-{value}", key(issue)), [Node::reading(children)]),
        Node::reading([Node::row([Node::input(panel.ask_field()).placeholder(ask), icon_button("ask", "icons/arrow-up.svg", "Ask the agent")])
          .gap(Gap::Small)
          .between()]),
      ])
      .gap(Gap::None),
      side(panel, issue),
    ),
  ])
  .gap(Gap::None)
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
