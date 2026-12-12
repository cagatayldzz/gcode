// Issues: the issues of the open project's repository on GitHub, or the work items of its Azure DevOps project. The app runs this
// script in a sandbox and draws what `view` returns; it reaches the service only through `request`, which is limited to the open project's repository and signs in with the user's account.

// Initialize the serializable state shared by event handling and view rendering.
fn init() {
  #{ filter: "open", issues: [], query: "", selected: (), composing: false, reviewing: false, draft: #{ title: "", body: "" }, kind: "Task", error: "", form_error: "", loaded: false, badge: 0 }
}

// ---- elements -------------------------------------------------------------------------------------------------------------------

// These builders return host view nodes and leave rendering to the desktop application.
fn column(children, gap, pad) { #{ kind: "column", children: children, gap: gap, pad: pad } }
fn row(children) { #{ kind: "row", children: children, gap: "small" } }
fn between(children) { #{ kind: "row", children: children, between: true } }
fn label(text, style, tone) { #{ kind: "text", text: text, style: style, tone: tone } }
fn button(id, text, style) { #{ kind: "button", id: id, label: text, style: style } }
fn icon_button(id, icon, tooltip) { #{ kind: "button", id: id, icon: icon, tooltip: tooltip, style: "ghost" } }

// ---- reading and changing ---------------------------------------------------------------------------------------------------------

// Normalize the GitHub payload before handing it to the shared list and detail views.
fn issue(item) {
  let labels = [];
  for tag in item.labels {
    labels.push(if type_of(tag) == "map" { tag.name } else { tag });
  }
  #{
    number: item.number,
    title: item.title,
    body: item.body ?? "",
    author: item.user.login,
    url: item.html_url,
    open: item.state == "open",
    labels: labels,
    comments: item.comments,
    created: item.created_at ?? ""
  }
}


// ---- Azure DevOps Boards -------------------------------------------------------------------------------------------------------------

// Pin the Boards API version and request only the fields used by the view.
fn AZURE() { "api-version=7.1" }
fn AZURE_FIELDS() { "System.Id,System.Title,System.State,System.WorkItemType,System.CreatedBy,System.CreatedDate,System.Description,System.Tags,System.CommentCount" }

// Work item descriptions are HTML: keep the text.
fn plain(html) {
  let text = "";
  let tag = "";
  let inside = false;
  for ch in html.chars() {
    if ch == '<' { inside = true; tag = ""; continue; }
    if ch == '>' {
      inside = false;
      tag.to_lower();
      // Line breaks and the ends of blocks start a new line; inline tags (bold, links) do not.
      let name = if tag.starts_with("/") { tag.sub_string(1) } else { tag };
      for block in ["br", "div", "p", "li", "h1", "h2", "h3", "tr"] {
        if name == block || name.starts_with(block + " ") || name.starts_with(block + "/") {
          if text != "" && !text.ends_with("\n") { text += "\n"; }
        }
      }
      continue;
    }
    if inside { tag += ch; } else { text += ch; }
  }
  text.replace("&nbsp;", " ");
  text.replace("&lt;", "<");
  text.replace("&gt;", ">");
  text.replace("&quot;", "\"");
  text.replace("&#39;", "'");
  text.replace("&amp;", "&");
  text.trim();
  text
}

// Map Boards fields to the shared issue shape, including open state and visible labels.
fn work_item(item) {
  let fields = item.fields;
  let state = fields["System.State"] ?? "";
  let tags = [];
  for tag in (fields["System.Tags"] ?? "").split(";") {
    tag.trim();
    if tag != "" { tags.push(tag); }
  }
  let kind = fields["System.WorkItemType"] ?? "";
  if kind != "" { tags.insert(0, kind); }
  #{
    number: item.id,
    title: fields["System.Title"] ?? "",
    body: plain(fields["System.Description"] ?? ""),
    author: (fields["System.CreatedBy"] ?? #{}).displayName ?? "",
    url: item._links.html.href,
    open: !(state in ["Closed", "Done", "Removed", "Resolved"]),
    state: state,
    labels: tags,
    comments: fields["System.CommentCount"] ?? 0,
    created: fields["System.CreatedDate"] ?? ""
  }
}

// Find IDs with WIQL, then fetch their display fields in one bounded request.
fn azure_load(state, repo) {
  let closed = "('Closed', 'Done', 'Removed', 'Resolved')";
  let test = if state.filter == "open" { "NOT IN" } else { "IN" };
  let query = `SELECT [System.Id] FROM WorkItems WHERE [System.TeamProject] = @project AND [System.State] ${test} ${closed} ORDER BY [System.ChangedDate] DESC`;
  let found = request("POST", `${repo.path}/_apis/wit/wiql?${AZURE()}&$top=100`, #{ query: query });
  let ids = "";
  let count = 0;
  for item in found.workItems {
    if count > 0 { ids += ","; }
    ids += item.id.to_string();
    count += 1;
  }
  let issues = [];
  if count > 0 {
    // Azure DevOps answers for at most 200 items at a time.
    let items = request("GET", `${repo.path}/_apis/wit/workitems?ids=${ids}&fields=${AZURE_FIELDS()}&${AZURE()}`);
    for item in items.value { issues.push(work_item(item)); }
    issues.sort(|a, b| if a.number > b.number { -1 } else if a.number < b.number { 1 } else { 0 });
  }
  issues
}

// Create a Boards work item using the required JSON Patch request body.
fn azure_create(repo, kind, title, body) {
  let ops = [#{ op: "add", path: "/fields/System.Title", value: title }];
  if body != "" { ops.push(#{ op: "add", path: "/fields/System.Description", value: body }); }
  work_item(request("POST", `${repo.path}/_apis/wit/workitems/$${kind}?${AZURE()}`, ops))
}

// Update the Boards state and normalize the resulting work item.
fn azure_toggle(current) {
  let next = if current.open { "Closed" } else { "Active" };
  work_item(request("PATCH", `${repository().path}/_apis/wit/workitems/${current.number}?${AZURE()}`, [#{ op: "add", path: "/fields/System.State", value: next }]))
}

// Load the selected open or closed list through the repository host connection.
fn load(state) {
  let state = fetch(state);
  // The activity button counts the open ones; the closed list does not change that count, and a failed load has none to count.
  if state.error != "" { state.badge = 0; }
  else if state.filter == "open" { state.badge = state.issues.len(); }
  state
}

// Read the selected list from the repository host into the state.
fn fetch(state) {
  state.loaded = true;
  let repo = repository();
  if repo == () {
    state.issues = [];
    state.error = "Connect the account of this repository's host in Settings → Accounts to see its issues.";
    return state;
  }
  if repo.provider == "azure-devops" {
    try {
      state.issues = azure_load(state, repo);
      state.error = "";
    } catch (err) {
      state.issues = [];
      state.error = err.to_string();
    }
    return state;
  }
  if repo.provider != "github" {
    state.issues = [];
    state.error = "Issues are available for GitHub and Azure DevOps repositories.";
    return state;
  }
  try {
    let items = request("GET", `${repo.path}/issues?state=${state.filter}&sort=created&direction=desc&per_page=100`);
    let issues = [];
    for item in items {
      // GitHub lists pull requests among the issues.
      if "pull_request" in item { continue; }
      issues.push(issue(item));
    }
    state.issues = issues;
    state.error = "";
  } catch (err) {
    state.issues = [];
    state.error = err.to_string();
  }
  state
}

// Freeze the reviewed text and destination before showing the publish action.
fn review(state, values) {
  let title = values.title ?? "";
  title.trim();
  state.draft = #{ title: title, body: values.body ?? "" };
  if title == "" {
    state.form_error = "Enter a title for the issue.";
    return state;
  }
  let repo = repository();
  if repo == () || !(repo.provider in ["github", "azure-devops"]) {
    state.form_error = "Connect a GitHub or Azure DevOps account for this repository in Settings → Accounts.";
    return state;
  }
  state.draft.target = repo.url;
  state.draft.kind = state.kind;
  state.form_error = "";
  state.reviewing = true;
  state
}

// Publish the reviewed draft and select the result after refreshing the open list.
fn create(state) {
  let repo = repository();
  if repo == () || repo.url != state.draft.target {
    state.reviewing = false;
    state.form_error = "The repository connection changed. Review the draft again before publishing.";
    return state;
  }
  let draft = state.draft;
  try {
    let created = if repo.provider == "azure-devops" {
      azure_create(repo, draft.kind, draft.title, draft.body)
    } else {
      issue(request("POST", `${repo.path}/issues`, #{ title: draft.title, body: draft.body }))
    };
    notify(`Opened issue #${created.number}: ${created.title}`);
    state.composing = false;
    state.reviewing = false;
    state.form_error = "";
    state.filter = "open";
    state.selected = created;
    return load(state);
  } catch (err) {
    state.form_error = err.to_string();
  }
  state
}

// Change the selected item's open state and refresh the visible list.
fn toggle(state) {
  let current = state.selected;
  try {
    if repository().provider == "azure-devops" {
      state.selected = azure_toggle(current);
      return load(state);
    }
    let changed = issue(request("PATCH", `${repository().path}/issues/${current.number}`, #{ state: if current.open { "closed" } else { "open" } }));
    state.selected = changed;
    return load(state);
  } catch (err) {
    notify(err.to_string());
  }
  state
}

// Route host events by control ID and return the next extension state.
fn update(state, event) {
  let kind = event.kind;
  let id = event.id ?? "";
  if kind == "init" || (kind == "click" && id == "refresh") {
    return load(state);
  }
  if kind == "tab" && id == "kind" {
    state.kind = event.value;
    return state;
  }
  if kind == "tab" && id == "filter" {
    state.filter = event.value;
    state.selected = ();
    return load(state);
  }
  if kind == "input" && id == "query" {
    state.query = event.value;
    return state;
  }
  if kind == "select" {
    let number = parse_int(id.sub_string(6));
    for item in state.issues {
      if item.number == number { state.selected = item; }
    }
    state.composing = false;
    state.reviewing = false;
    return state;
  }
  if kind == "click" {
    if id == "new" && !state.composing {
      state.composing = true;
      state.reviewing = false;
      state.selected = ();
      state.draft = #{ title: "", body: "" };
      state.form_error = "";
    }
    if id == "cancel" || id == "close" { state.composing = false; state.reviewing = false; state.selected = (); }
    if id == "review" && state.composing && !state.reviewing { return review(state, event.values); }
    if id == "edit" && state.reviewing { state.reviewing = false; state.form_error = ""; }
    if id == "publish" && state.composing && state.reviewing { return create(state); }
    if id == "accounts" { open_accounts(); }
    if id == "toggle" && state.selected != () { return toggle(state); }
    if id == "browser" && state.selected != () { open_url(state.selected.url); }
  }
  state
}

// ---- what is shown ------------------------------------------------------------------------------------------------------------------

// Build the issue subtitle from the fields that are available.
fn meta(item) {
  let text = `#${item.number}`;
  if item.author != "" { text += ` · ${item.author}`; }
  let when = ago(item.created);
  if when != "" { text += ` · ${when}`; }
  if item.comments == 1 { text += " · 1 comment"; }
  if item.comments > 1 { text += ` · ${item.comments} comments`; }
  text
}

// Hide local filter misses and keep row identities tied to issue numbers.
fn rows(state) {
  let query = state.query.to_lower();
  let rows = [];
  for item in state.issues {
    if query != "" && !(item.title.to_lower().contains(query) || `#${item.number}`.contains(query) || item.author.to_lower().contains(query)) {
      continue;
    }
    rows.push(#{
      kind: "item",
      id: `issue-${item.number}`,
      title: item.title,
      subtitle: meta(item),
      icon: if item.open { "icons/circle-dot.svg" } else { "icons/circle-check.svg" },
      tone: if item.open { "success" } else { "accent" },
      selected: state.selected != () && state.selected.number == item.number
    });
  }
  rows
}

fn empty(icon, title, description) { #{ kind: "empty", icon: icon, title: title, description: description } }

// What the list says when it has nothing to list: a short picture, what it means and what to do about it.
fn nothing(state) {
  let azure = repository() != () && repository().provider == "azure-devops";
  let noun = if azure { "work items" } else { "issues" };
  if state.error != "" {
    // The host refused the token: a private repository needs a token that may read it, so say so and offer the page that fixes it.
    if state.error.contains("the token lacks a permission") || state.error.contains("rejected the token") {
      return column([
        empty("icons/info.svg", "Permission needed", "The token of your account cannot read the " + noun + " of this repository. If the repository is private, give the token access to it and the Issues permission (Read and write for a fine-grained token, or the `repo` scope for a classic one). " + state.error),
        #{ kind: "row", center: true, children: [button("accounts", "Open Accounts", "primary")] }
      ], "none", false);
    }
    return column([empty("icons/info.svg", "Cannot show the " + noun, state.error)], "none", false);
  }
  if state.query != "" {
    return column([empty("icons/circle-dot.svg", "No match", `Nothing in the list has "${state.query}" in its title, number or author.`)], "none", false);
  }
  if state.filter == "open" {
    return column([
      empty("icons/circle-dot.svg", "No open " + noun, "Everything is done, or nothing was opened yet."),
      #{ kind: "row", center: true, children: [button("new", if azure { "New work item" } else { "New issue" }, "primary")] }
    ], "none", false);
  }
  column([empty("icons/circle-check.svg", "No closed " + noun, "What is closed shows up here.")], "none", false)
}

// Build the persistent issue controls above the scrollable results list.
fn sidebar(state) {
  let found = rows(state);
  let azure = repository() != () && repository().provider == "azure-devops";
  let body = if state.error != "" {
    nothing(state)
  } else if !state.loaded {
    #{ kind: "spinner", text: "Loading…" }
  } else if found.len() == 0 {
    nothing(state)
  } else {
    #{ kind: "list", children: found }
  };
  column([
    column([
      between([
        label(if azure { "Work items" } else { "Issues" }, "bold", "normal"),
        row([icon_button("new", "icons/plus.svg", if azure { "New work item" } else { "New issue" }), icon_button("refresh", "icons/refresh-cw.svg", "Refresh")])
      ])
    ], "small", true),
    #{ kind: "tabs", id: "filter", value: state.filter, items: [#{ id: "open", label: "Open" }, #{ id: "closed", label: "Closed" }] },
    column([#{ kind: "input", id: "query", placeholder: if azure { "Filter work items" } else { "Filter issues" }, live: true }], "small", true),
    #{ kind: "divider" },
    #{ kind: "scroll", id: "issues", children: [body] }
  ], "none", false)
}

// Render the provider-specific creation form and preserve any validation error.
fn form(state) {
  let repo = repository();
  let azure = repo != () && repo.provider == "azure-devops";
  let children = [
    label(if azure { "New work item" } else { "New issue" }, "title", "normal"),
    #{ kind: "input", id: "title", placeholder: "Title (required)", value: state.draft.title },
    #{ kind: "input", id: "body", placeholder: "Description", lines: 8, value: state.draft.body }
  ];
  if azure {
    children.insert(1, #{ kind: "tabs", id: "kind", value: state.kind, items: [#{ id: "Task", label: "Task" }, #{ id: "Bug", label: "Bug" }] });
  }
  if state.form_error != "" { children.push(label(state.form_error, "body", "danger")); }
  children.push(row([button("review", "Preview", "primary"), button("cancel", "Cancel", "outline")]));
  #{ kind: "scroll", id: "page", children: [column(children, "large", true)] }
}

// Show exactly what will be sent, with an edit path back to the draft.
fn preview(state) {
  let draft = state.draft;
  let children = [
    label("Review before publishing", "title", "normal"),
    label(draft.target, "body", "muted"),
    label(draft.title, "bold", "normal"),
    label(if draft.body == "" { "No description provided." } else { draft.body }, "body", "normal")
  ];
  let repo = repository();
  if repo != () && repo.provider == "azure-devops" { children.insert(2, label(draft.kind, "body", "muted")); }
  if state.form_error != "" { children.push(label(state.form_error, "body", "danger")); }
  children.push(row([button("publish", "Publish", "primary"), button("edit", "Edit draft", "outline"), button("cancel", "Cancel", "outline")]));
  #{ kind: "scroll", id: "page", children: [column(children, "large", true)] }
}

// Choose the creation form or selected issue details for the main pane.
fn page(state) {
  if state.composing { return if state.reviewing { preview(state) } else { form(state) }; }
  if state.selected == () { return (); }
  let item = state.selected;
  let tags = [];
  for tag in item.labels { tags.push(#{ kind: "badge", text: tag, tone: "accent" }); }
  let text = if item.body == "" { label("No description provided.", "body", "muted") } else { label(item.body, "body", "normal") };
  #{
    kind: "scroll",
    id: "page",
    children: [column([
      between([label(item.title, "title", "normal"), icon_button("close", "icons/x.svg", "Close")]),
      label(`${if item.open { "Open" } else { "Closed" }} · ${meta(item)}`, "body", "muted"),
      #{ kind: "row", children: tags, gap: "small", wrap: true },
      row([button("toggle", if item.open { "Close issue" } else { "Reopen issue" }, "outline"), button("browser", "Open in browser", "outline")]),
      #{ kind: "divider" },
      text
    ], "large", true)]
  }
}

// Return both workspace regions to the host after each state update.
fn view(state) {
  #{ sidebar: sidebar(state), page: page(state) }
}
