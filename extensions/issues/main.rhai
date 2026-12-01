// Issues: the issues of the open project's repository on GitHub. The app runs this script in a sandbox and draws what `view` returns;
// it reaches GitHub only through `request`, which is limited to the open project's repository and signs in with the user's account.

fn init() {
  #{ filter: "open", issues: [], query: "", selected: (), composing: false, error: "", form_error: "", loaded: false }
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

fn load(state) {
  state.loaded = true;
  let repo = repository();
  if repo == () {
    state.issues = [];
    state.error = "Connect the account of this repository's host in Settings → Accounts to see its issues.";
    return state;
  }
  if repo.provider != "github" {
    state.issues = [];
    state.error = "Issues are available for GitHub repositories.";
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
    let created = issue(request("POST", `${repository().path}/issues`, #{ title: title, body: values.body ?? "" }));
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

fn sidebar(state) {
  let found = rows(state);
  let body = if state.error != "" {
    column([label(state.error, "body", "muted")], "none", true)
  } else if !state.loaded {
    #{ kind: "spinner", text: "Loading the issues…" }
  } else if found.len() == 0 {
    column([label(if state.filter == "open" { "No open issues." } else { "No closed issues." }, "body", "muted")], "none", true)
  } else {
    #{ kind: "list", children: found }
  };
  column([
    column([
      between([
        label("Issues", "bold", "normal"),
        row([icon_button("new", "icons/plus.svg", "New issue"), icon_button("refresh", "icons/refresh-cw.svg", "Refresh")])
      ]),
      #{ kind: "tabs", id: "filter", value: state.filter, items: [#{ id: "open", label: "Open" }, #{ id: "closed", label: "Closed" }] },
      #{ kind: "input", id: "query", placeholder: "Filter issues", live: true }
    ], "small", true),
    #{ kind: "divider" },
    #{ kind: "scroll", id: "issues", children: [body] }
  ], "none", false)
}

fn form(state) {
  let children = [
    label("New issue", "title", "normal"),
    #{ kind: "input", id: "title", placeholder: "Title (required)" },
    #{ kind: "input", id: "body", placeholder: "Description", lines: 8 }
  ];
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
