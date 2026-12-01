// Issues: the issues of the open project's repository on GitHub or GitLab, or the work items of its Azure DevOps project. The app runs this
// script in a sandbox and draws what `view` returns; it reaches the service only through `request`, which is limited to the open project's repository and signs in with the user's account.

fn init() {
  #{ filter: "open", issues: [], query: "", selected: (), composing: false, kind: "Task", error: "", form_error: "", loaded: false }
}

// ---- elements -------------------------------------------------------------------------------------------------------------------

fn column(children, gap, pad) { #{ kind: "column", children: children, gap: gap, pad: pad } }
fn row(children) { #{ kind: "row", children: children, gap: "small" } }
fn between(children) { #{ kind: "row", children: children, between: true } }
fn label(text, style, tone) { #{ kind: "text", text: text, style: style, tone: tone } }
fn button(id, text, style) { #{ kind: "button", id: id, label: text, style: style } }
fn icon_button(id, icon, tooltip) { #{ kind: "button", id: id, icon: icon, tooltip: tooltip, style: "ghost" } }

// ---- reading and changing ---------------------------------------------------------------------------------------------------------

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

fn azure_create(state, title, body) {
  let ops = [#{ op: "add", path: "/fields/System.Title", value: title }];
  if body != "" { ops.push(#{ op: "add", path: "/fields/System.Description", value: body }); }
  work_item(request("POST", `${repository().path}/_apis/wit/workitems/$${state.kind}?${AZURE()}`, ops))
}

fn azure_toggle(current) {
  let next = if current.open { "Closed" } else { "Active" };
  work_item(request("PATCH", `${repository().path}/_apis/wit/workitems/${current.number}?${AZURE()}`, [#{ op: "add", path: "/fields/System.State", value: next }]))
}

fn load(state) {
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

fn create(state, values) {
  let title = values.title ?? "";
  title.trim();
  if title == "" {
    state.form_error = "Enter a title for the issue.";
    return state;
  }
  try {
    let created = if repository().provider == "azure-devops" {
      azure_create(state, title, values.body ?? "")
    } else {
      issue(request("POST", `${repository().path}/issues`, #{ title: title, body: values.body ?? "" }))
    };
    notify(`Opened issue #${created.number}: ${created.title}`);
    state.composing = false;
    state.form_error = "";
    state.filter = "open";
    state.selected = created;
    return load(state);
  } catch (err) {
    state.form_error = err.to_string();
  }
  state
}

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
    return state;
  }
  if kind == "click" {
    if id == "new" { state.composing = true; state.selected = (); state.form_error = ""; }
    if id == "cancel" || id == "close" { state.composing = false; state.selected = (); }
    if id == "create" { return create(state, event.values); }
    if id == "toggle" && state.selected != () { return toggle(state); }
    if id == "browser" && state.selected != () { open_url(state.selected.url); }
  }
  state
}

// ---- what is shown ------------------------------------------------------------------------------------------------------------------

fn meta(item) {
  let text = `#${item.number}`;
  if item.author != "" { text += ` · ${item.author}`; }
  let when = ago(item.created);
  if when != "" { text += ` · ${when}`; }
  if item.comments == 1 { text += " · 1 comment"; }
  if item.comments > 1 { text += ` · ${item.comments} comments`; }
  text
}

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

fn form(state) {
  let children = [
    label(if repository().provider == "azure-devops" { "New work item" } else { "New issue" }, "title", "normal"),
    #{ kind: "input", id: "title", placeholder: "Title (required)" },
    #{ kind: "input", id: "body", placeholder: "Description", lines: 8 }
  ];
  if repository().provider == "azure-devops" {
    children.insert(1, #{ kind: "tabs", id: "kind", value: state.kind, items: [#{ id: "Task", label: "Task" }, #{ id: "Bug", label: "Bug" }] });
  }
  if state.form_error != "" { children.push(label(state.form_error, "body", "danger")); }
  children.push(row([button("create", "Create issue", "primary"), button("cancel", "Cancel", "outline")]));
  #{ kind: "scroll", id: "page", children: [column(children, "large", true)] }
}

fn page(state) {
  if state.composing { return form(state); }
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

fn view(state) {
  #{ sidebar: sidebar(state), page: page(state) }
}
