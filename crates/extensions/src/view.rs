//! What a panel shows: a tree of plain elements that the app draws with its own components. A panel never draws anything; it
//! describes what should be there, and the app decides how it looks.

/// How an element is colored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
  #[default]
  Normal,
  Muted,
  Success,
  Danger,
  Warning,
  Accent,
}

/// How a piece of text is set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextStyle {
  #[default]
  Body,
  Title,
  Bold,
  Small,
}

/// The space between the children of a column or a row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gap {
  None,
  Small,
  #[default]
  Medium,
  Large,
}

/// How a button looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonStyle {
  Primary,
  #[default]
  Outline,
  Ghost,
}

/// A question the user answers before an action of a row or a button runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
  pub title: String,
  pub description: String,
  /// The label of the button that goes ahead.
  pub ok: String,
}

/// An action in the context menu of a row. Choosing it (after its confirmation, when it has one) sends `Event::Menu`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemAction {
  pub id: String,
  pub label: String,
  pub icon: Option<String>,
  pub confirm: Option<Confirm>,
}

/// One line of the menu a [`Node::Menu`] opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
  /// A small title over the choices that follow.
  Heading(String),
  Separator,
  /// A line that can be chosen, which sends `Event::Click` with its `id`. `translate` is false for words that are the user's or a
  /// service's own, such as the name of a label.
  Choice {
    id: String,
    label: String,
    icon: Option<String>,
    checked: bool,
    translate: bool,
  },
  /// A line that opens more lines beside the menu.
  Submenu {
    label: String,
    icon: Option<String>,
    entries: Vec<MenuEntry>,
  },
}

/// A row of a list of things to review: the title over who wrote it, when, and the number.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
  pub id: String,
  pub title: String,
  pub author: String,
  pub when: String,
  pub number: String,
  pub icon: Option<String>,
  pub tone: Tone,
  pub selected: bool,
  pub pinned: bool,
  pub menu: Vec<ItemAction>,
}

/// One point of a [`Node::Timeline`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Moment {
  /// What happened ("ada commented").
  pub title: String,
  pub when: String,
  /// What was said, cut short; empty for none.
  pub text: String,
}

/// One element of a view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
  /// `pad`: space around the children, inside the column.
  Column {
    children: Vec<Node>,
    gap: Gap,
    pad: bool,
  },
  /// `between`: the first child at the left edge and the last at the right edge. `center`: the children in the middle.
  Row {
    children: Vec<Node>,
    gap: Gap,
    between: bool,
    center: bool,
    wrap: bool,
  },
  Text {
    text: String,
    style: TextStyle,
    tone: Tone,
  },
  Badge {
    text: String,
    tone: Tone,
  },
  /// The heading of a group of rows, with how many rows it holds when `count` is not empty.
  Heading {
    text: String,
    count: String,
  },
  Button {
    id: String,
    label: String,
    icon: Option<String>,
    style: ButtonStyle,
    disabled: bool,
    tooltip: String,
    /// Asked before the press is sent to the panel.
    confirm: Option<Confirm>,
  },
  /// A text field. The app keeps what is typed; the panel reads it from the fields of the next event, or at once when `live`.
  Input {
    id: String,
    placeholder: String,
    value: String,
    lines: u32,
    live: bool,
    /// A multi-line field that takes all the height left in its column, as the editor of a note does.
    fill: bool,
    /// A field that hands the images pasted into it to the panel (see [`Event::Attach`]) instead of ignoring them.
    attach: bool,
  },
  /// Text written in Markdown, drawn formatted. An image written as `![name](attachment:FILE)` shows the file the panel attached.
  Markdown {
    text: String,
  },
  /// A row of choices of which one is chosen.
  Tabs {
    id: String,
    items: Vec<(String, String)>,
    value: String,
  },
  /// Items that can be chosen.
  List {
    children: Vec<Node>,
  },
  Item {
    id: String,
    title: String,
    subtitle: String,
    icon: Option<String>,
    tone: Tone,
    selected: bool,
    menu: Vec<ItemAction>,
  },
  Spinner {
    text: String,
  },
  /// Grey placeholders shaped like list rows, shown while a list is being read.
  Skeleton {
    rows: u8,
  },
  Empty {
    title: String,
    description: String,
    /// The path of an icon shown above the title; empty for none.
    icon: String,
  },
  /// A region that scrolls; its `id` keeps the scroll position between redraws.
  Scroll {
    id: String,
    children: Vec<Node>,
  },
  Divider,
  /// A bordered, rounded block as wide as its place that holds its children as rows, one under another with a line between them.
  Card {
    children: Vec<Node>,
  },
  /// An icon button that opens a menu. Since contract 1.2.
  Menu {
    id: String,
    icon: String,
    tooltip: String,
    entries: Vec<MenuEntry>,
  },
  /// A compact row of choices (id, label, count) of which `value` is chosen; a choice sends `Event::Tab`. An empty count shows none.
  /// Since contract 1.2.
  Segments {
    id: String,
    items: Vec<(String, String, String)>,
    value: String,
  },
  /// A row of a review list. Choosing it sends `Event::Select`. Since contract 1.2.
  Entry(Box<Entry>),
  /// What happened, one point under another along a line. Since contract 1.2.
  Timeline {
    moments: Vec<Moment>,
  },
  /// Children in a centered column of a comfortable width for reading. Since contract 1.2.
  Reading {
    children: Vec<Node>,
  },
  /// The main content with a narrow column at its right for what describes it and what can be done with it; each side scrolls on its
  /// own when it holds a [`Node::Scroll`]. Since contract 1.3.
  Split {
    main: Box<Node>,
    side: Box<Node>,
  },
  /// A large heading followed by the number of the thing it names, drawn muted. Since contract 1.4.
  Title {
    text: String,
    number: String,
  },
  /// Something a person wrote, in a bordered block: a header with who and when, over its content. Since contract 1.4.
  Post(Box<Post>),
}

/// What a [`Node::Post`] holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Post {
  /// Tells the blocks of one view apart.
  pub id: String,
  pub author: String,
  /// What the author did and when ("commented 4h ago").
  pub meta: String,
  /// A word about the author shown at the right of the header; empty for none.
  pub badge: String,
  /// The choices of the header's menu; no menu when empty.
  pub menu: Vec<MenuEntry>,
  pub children: Vec<Node>,
}

/// What a panel shows: the sidebar, and a page for the main area when there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
  pub sidebar: Node,
  pub page: Option<Node>,
}

/// An icon path is only accepted when it names an icon of the app.
fn icon_path(icon: &str) -> Option<String> {
  (icon.starts_with("icons/") && !icon.contains("..")).then(|| icon.to_string())
}

// Constructors: one for each kind of element, with the plain defaults.
impl Node {
  /// Children one under another.
  pub fn column(children: impl IntoIterator<Item = Node>) -> Node {
    Node::Column { children: children.into_iter().collect(), gap: Gap::Medium, pad: false }
  }

  /// Children side by side.
  pub fn row(children: impl IntoIterator<Item = Node>) -> Node {
    Node::Row { children: children.into_iter().collect(), gap: Gap::Medium, between: false, center: false, wrap: false }
  }

  /// A line of body text.
  pub fn text(text: impl Into<String>) -> Node {
    Node::Text { text: text.into(), style: TextStyle::Body, tone: Tone::Normal }
  }

  /// A small colored pill.
  pub fn badge(text: impl Into<String>) -> Node {
    Node::Badge { text: text.into(), tone: Tone::Normal }
  }

  /// A card of rows: each child is one row of it.
  pub fn card(children: impl IntoIterator<Item = Node>) -> Node {
    Node::Card { children: children.into_iter().collect() }
  }

  /// The heading of a group of rows; `count` is empty for none.
  pub fn heading(text: impl Into<String>, count: impl Into<String>) -> Node {
    Node::Heading { text: text.into(), count: count.into() }
  }

  /// A button; give it a label, an icon or both with [`Node::label`] and [`Node::icon`].
  pub fn button(id: impl Into<String>) -> Node {
    Node::Button {
      id: id.into(),
      label: String::new(),
      icon: None,
      style: ButtonStyle::Outline,
      disabled: false,
      tooltip: String::new(),
      confirm: None,
    }
  }

  /// A one-line text field.
  pub fn input(id: impl Into<String>) -> Node {
    Node::Input { id: id.into(), placeholder: String::new(), value: String::new(), lines: 1, live: false, fill: false, attach: false }
  }

  /// Text written in Markdown, drawn formatted.
  pub fn markdown(text: impl Into<String>) -> Node {
    Node::Markdown { text: text.into() }
  }

  /// A row of choices (`id`, label) of which `value` is chosen.
  pub fn tabs(id: impl Into<String>, items: impl IntoIterator<Item = (&'static str, &'static str)>, value: impl Into<String>) -> Node {
    Node::Tabs { id: id.into(), items: items.into_iter().map(|(id, label)| (id.to_string(), label.to_string())).collect(), value: value.into() }
  }

  /// Rows that can be chosen.
  pub fn list(children: impl IntoIterator<Item = Node>) -> Node {
    Node::List { children: children.into_iter().collect() }
  }

  /// A row of a list.
  pub fn item(id: impl Into<String>, title: impl Into<String>) -> Node {
    Node::Item { id: id.into(), title: title.into(), subtitle: String::new(), icon: None, tone: Tone::Normal, selected: false, menu: Vec::new() }
  }

  /// A spinner with a line of text.
  pub fn spinner(text: impl Into<String>) -> Node {
    Node::Spinner { text: text.into() }
  }

  /// `rows` placeholder rows that stand for a list that is being read.
  pub fn skeleton(rows: u8) -> Node {
    Node::Skeleton { rows }
  }

  /// A note that there is nothing to show, with what it means.
  pub fn empty(title: impl Into<String>, description: impl Into<String>) -> Node {
    Node::Empty { title: title.into(), description: description.into(), icon: String::new() }
  }

  /// A region that scrolls.
  pub fn scroll(id: impl Into<String>, children: impl IntoIterator<Item = Node>) -> Node {
    Node::Scroll { id: id.into(), children: children.into_iter().collect() }
  }

  /// An icon button that opens a menu of `entries`.
  pub fn menu_button(id: impl Into<String>, icon: &str, tooltip: impl Into<String>, entries: impl IntoIterator<Item = MenuEntry>) -> Node {
    Node::Menu { id: id.into(), icon: icon_path(icon).unwrap_or_default(), tooltip: tooltip.into(), entries: entries.into_iter().collect() }
  }

  /// A compact row of choices (id, label, count) of which `value` is chosen.
  pub fn segments(id: impl Into<String>, items: impl IntoIterator<Item = (String, String, String)>, value: impl Into<String>) -> Node {
    Node::Segments { id: id.into(), items: items.into_iter().collect(), value: value.into() }
  }

  /// A row of a review list.
  pub fn entry(entry: Entry) -> Node {
    Node::Entry(Box::new(Entry { icon: entry.icon.as_deref().and_then(icon_path), ..entry }))
  }

  /// What happened, in order.
  pub fn timeline(moments: impl IntoIterator<Item = Moment>) -> Node {
    Node::Timeline { moments: moments.into_iter().collect() }
  }

  /// A centered column for reading.
  pub fn reading(children: impl IntoIterator<Item = Node>) -> Node {
    Node::Reading { children: children.into_iter().collect() }
  }

  /// `main` with a narrow column, `side`, at its right.
  pub fn split(main: Node, side: Node) -> Node {
    Node::Split { main: Box::new(main), side: Box::new(side) }
  }

  /// A heading with the number of what it names.
  pub fn title(text: impl Into<String>, number: impl Into<String>) -> Node {
    Node::Title { text: text.into(), number: number.into() }
  }

  /// A block with what a person wrote.
  pub fn post(post: Post) -> Node {
    Node::Post(Box::new(post))
  }

  /// A thin line across the width.
  pub fn divider() -> Node {
    Node::Divider
  }
}

// Modifiers: each one changes what it applies to and leaves any other kind of element as it was.
impl Node {
  /// The space between the children of a column or a row.
  pub fn gap(mut self, value: Gap) -> Node {
    if let Node::Column { gap, .. } | Node::Row { gap, .. } = &mut self {
      *gap = value;
    }
    self
  }

  /// Space around the children of a column.
  pub fn pad(mut self) -> Node {
    if let Node::Column { pad, .. } = &mut self {
      *pad = true;
    }
    self
  }

  /// A row with its first child at the left edge and its last at the right edge.
  pub fn between(mut self) -> Node {
    if let Node::Row { between, .. } = &mut self {
      *between = true;
    }
    self
  }

  /// A row with its children in the middle.
  pub fn center(mut self) -> Node {
    if let Node::Row { center, .. } = &mut self {
      *center = true;
    }
    self
  }

  /// A row whose children continue on the next line when they do not fit.
  pub fn wrap(mut self) -> Node {
    if let Node::Row { wrap, .. } = &mut self {
      *wrap = true;
    }
    self
  }

  /// How a piece of text is set.
  pub fn style(mut self, value: TextStyle) -> Node {
    if let Node::Text { style, .. } = &mut self {
      *style = value;
    }
    self
  }

  /// The color of a text, a badge or the icon of a row.
  pub fn tone(mut self, value: Tone) -> Node {
    if let Node::Text { tone, .. } | Node::Badge { tone, .. } | Node::Item { tone, .. } = &mut self {
      *tone = value;
    }
    self
  }

  /// The words on a button.
  pub fn label(mut self, value: impl Into<String>) -> Node {
    if let Node::Button { label, .. } = &mut self {
      *label = value.into();
    }
    self
  }

  /// The icon of a button or a row; a path that is not an icon of the app is ignored.
  pub fn icon(mut self, value: &str) -> Node {
    match &mut self {
      Node::Button { icon, .. } | Node::Item { icon, .. } => *icon = icon_path(value),
      Node::Empty { icon, .. } => *icon = icon_path(value).unwrap_or_default(),
      _ => {}
    }
    self
  }

  /// How a button looks.
  pub fn button_style(mut self, value: ButtonStyle) -> Node {
    if let Node::Button { style, .. } = &mut self {
      *style = value;
    }
    self
  }

  /// A button that cannot be pressed.
  pub fn disabled(mut self, value: bool) -> Node {
    if let Node::Button { disabled, .. } = &mut self {
      *disabled = value;
    }
    self
  }

  /// The hint that shows on a button when the pointer rests on it.
  pub fn tooltip(mut self, value: impl Into<String>) -> Node {
    if let Node::Button { tooltip, .. } = &mut self {
      *tooltip = value.into();
    }
    self
  }

  /// Makes a button ask this before its press reaches the panel.
  pub fn ask(mut self, title: impl Into<String>, description: impl Into<String>, ok: impl Into<String>) -> Node {
    if let Node::Button { confirm, .. } = &mut self {
      *confirm = Some(Confirm { title: title.into(), description: description.into(), ok: ok.into() });
    }
    self
  }

  /// The hint in an empty text field.
  pub fn placeholder(mut self, value: impl Into<String>) -> Node {
    if let Node::Input { placeholder, .. } = &mut self {
      *placeholder = value.into();
    }
    self
  }

  /// The text a field is given; a field is only overwritten when the panel says something different from the last time.
  pub fn value(mut self, text: impl Into<String>) -> Node {
    if let Node::Input { value, .. } = &mut self {
      *value = text.into();
    }
    self
  }

  /// A text area of this many lines.
  pub fn lines(mut self, count: u32) -> Node {
    if let Node::Input { lines, .. } = &mut self {
      *lines = count.clamp(1, 20);
    }
    self
  }

  /// A field that sends its text at every change.
  pub fn live(mut self) -> Node {
    if let Node::Input { live, .. } = &mut self {
      *live = true;
    }
    self
  }

  /// A text field that passes the images pasted into it to the panel.
  pub fn attachments(mut self) -> Node {
    if let Node::Input { attach, .. } = &mut self {
      *attach = true;
    }
    self
  }

  /// A text area that takes the height left in its column.
  pub fn fill(mut self) -> Node {
    if let Node::Input { fill, .. } = &mut self {
      *fill = true;
    }
    self
  }

  /// The second line of a row.
  pub fn subtitle(mut self, text: impl Into<String>) -> Node {
    if let Node::Item { subtitle, .. } = &mut self {
      *subtitle = text.into();
    }
    self
  }

  /// A row that is the chosen one.
  pub fn selected(mut self, value: bool) -> Node {
    if let Node::Item { selected, .. } = &mut self {
      *selected = value;
    }
    self
  }

  /// The actions in the context menu of a row.
  pub fn menu(mut self, actions: impl IntoIterator<Item = ItemAction>) -> Node {
    if let Node::Item { menu, .. } = &mut self {
      *menu = actions.into_iter().collect();
    }
    self
  }

  /// Calls `visit` for this element and every element below it.
  pub fn walk(&self, visit: &mut impl FnMut(&Node)) {
    visit(self);
    match self {
      Node::Column { children, .. }
      | Node::Row { children, .. }
      | Node::List { children }
      | Node::Scroll { children, .. }
      | Node::Card { children }
      | Node::Reading { children } => children.iter().for_each(|child| child.walk(visit)),
      Node::Post(post) => post.children.iter().for_each(|child| child.walk(visit)),
      Node::Split { main, side } => {
        main.walk(visit);
        side.walk(visit);
      }
      _ => {}
    }
  }
}

impl MenuEntry {
  /// A line that can be chosen, with the app's own words.
  pub fn choice(id: impl Into<String>, label: impl Into<String>, checked: bool) -> Self {
    Self::Choice { id: id.into(), label: label.into(), icon: None, checked, translate: true }
  }

  /// A choice with an icon of the app; any other kind of line is left as it is.
  pub fn icon(mut self, value: &str) -> Self {
    if let Self::Choice { icon, .. } | Self::Submenu { icon, .. } = &mut self {
      *icon = icon_path(value);
    }
    self
  }

  /// A choice whose words are shown as they are, not looked up in the translations.
  pub fn verbatim(mut self) -> Self {
    if let Self::Choice { translate, .. } = &mut self {
      *translate = false;
    }
    self
  }
}

impl ItemAction {
  /// An action of the context menu of a row.
  pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
    Self { id: id.into(), label: label.into(), icon: None, confirm: None }
  }

  /// The action with an icon of the app.
  pub fn icon(mut self, icon: &str) -> Self {
    self.icon = icon_path(icon);
    self
  }

  /// The action, which asks the user first.
  pub fn confirm(mut self, title: impl Into<String>, description: impl Into<String>, ok: impl Into<String>) -> Self {
    self.confirm = Some(Confirm { title: title.into(), description: description.into(), ok: ok.into() });
    self
  }
}

impl View {
  /// A view with a sidebar only.
  pub fn sidebar(sidebar: Node) -> View {
    View { sidebar, page: None }
  }

  /// The same view with a page in the main area.
  pub fn page(mut self, page: Option<Node>) -> View {
    self.page = page;
    self
  }
}
