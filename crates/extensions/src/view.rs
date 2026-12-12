//! What an extension's script shows: a tree of plain elements that the app draws with its own components. The script never draws
//! anything and never reaches the interface; it describes what should be there, and the app decides how it looks.

use serde_json::Value;

/// The most elements one view may have and how deep they may nest; more is cut, so a script cannot make the app draw without end.
const MAX_NODES: usize = 3000;
const MAX_DEPTH: usize = 24;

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
  },
  /// A text field. The app keeps what is typed; the script reads it from the `values` of the next event, or at once when `live`.
  Input {
    id: String,
    placeholder: String,
    value: String,
    lines: u32,
    live: bool,
    /// A multi-line field that takes all the height left in its column, as the editor of a note does.
    fill: bool,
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
  },
  Spinner {
    text: String,
  },
  Empty {
    title: String,
    description: String,
    /// The path of an icon of the extension shown above the title; empty for none.
    icon: String,
  },
  /// A region that scrolls; its `id` keeps the scroll position between redraws.
  Scroll {
    id: String,
    children: Vec<Node>,
  },
  Divider,
}

/// What `view(state)` returns: the sidebar, and a page for the main area when there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
  pub sidebar: Node,
  pub page: Option<Node>,
}

impl View {
  /// Reads `{"sidebar": node, "page": node | null}`.
  pub fn parse(value: &Value) -> Result<View, String> {
    let mut budget = MAX_NODES;
    let sidebar = Node::parse(&value["sidebar"], 0, &mut budget).ok_or("The view has no sidebar.")?;
    let page = Node::parse(&value["page"], 0, &mut budget);
    Ok(View { sidebar, page })
  }
}

impl Node {
  /// Decode a supported view node while respecting the shared size and nesting limits.
  fn parse(value: &Value, depth: usize, budget: &mut usize) -> Option<Node> {
    if !value.is_object() || depth > MAX_DEPTH || *budget == 0 {
      return None;
    }
    *budget -= 1;
    let text = |key: &str| value[key].as_str().unwrap_or_default().to_string();
    let flag = |key: &str| value[key].as_bool().unwrap_or(false);
    let optional = |key: &str| Some(text(key)).filter(|text| !text.is_empty());
    let tone = Tone::from_name(value["tone"].as_str().unwrap_or_default());
    let children = |key: &str, budget: &mut usize| -> Vec<Node> {
      value[key].as_array().map(|items| items.iter().filter_map(|item| Node::parse(item, depth + 1, budget)).collect()).unwrap_or_default()
    };
    Some(match value["kind"].as_str()? {
      "column" => {
        Node::Column { children: children("children", budget), gap: Gap::from_name(value["gap"].as_str().unwrap_or_default()), pad: flag("pad") }
      }
      "row" => Node::Row {
        children: children("children", budget),
        gap: Gap::from_name(value["gap"].as_str().unwrap_or_default()),
        between: flag("between"),
        center: flag("center"),
        wrap: flag("wrap"),
      },
      "text" => Node::Text {
        text: text("text"),
        style: match value["style"].as_str().unwrap_or_default() {
          "title" => TextStyle::Title,
          "bold" => TextStyle::Bold,
          "small" => TextStyle::Small,
          _ => TextStyle::Body,
        },
        tone,
      },
      "badge" => Node::Badge { text: text("text"), tone },
      // A count may be written as a number or as text.
      "heading" => Node::Heading {
        text: text("text"),
        count: value["count"].as_u64().map(|count| count.to_string()).or_else(|| value["count"].as_str().map(str::to_owned)).unwrap_or_default(),
      },
      "button" => Node::Button {
        id: text("id"),
        label: text("label"),
        icon: optional("icon").filter(|icon| icon.starts_with("icons/") && !icon.contains("..")),
        style: match value["style"].as_str().unwrap_or_default() {
          "primary" => ButtonStyle::Primary,
          "ghost" => ButtonStyle::Ghost,
          _ => ButtonStyle::Outline,
        },
        disabled: flag("disabled"),
        tooltip: text("tooltip"),
      },
      "input" => Node::Input {
        id: text("id"),
        placeholder: text("placeholder"),
        value: text("value"),
        lines: value["lines"].as_u64().unwrap_or(1).clamp(1, 20) as u32,
        live: flag("live"),
        fill: flag("fill"),
      },
      "tabs" => Node::Tabs {
        id: text("id"),
        items: value["items"]
          .as_array()
          .map(|items| {
            items
              .iter()
              .map(|item| (item["id"].as_str().unwrap_or_default().to_string(), item["label"].as_str().unwrap_or_default().to_string()))
              .collect()
          })
          .unwrap_or_default(),
        value: text("value"),
      },
      "list" => Node::List { children: children("children", budget) },
      "item" => Node::Item {
        id: text("id"),
        title: text("title"),
        subtitle: text("subtitle"),
        icon: optional("icon").filter(|icon| icon.starts_with("icons/") && !icon.contains("..")),
        tone,
        selected: flag("selected"),
      },
      "spinner" => Node::Spinner { text: text("text") },
      "empty" => Node::Empty { title: text("title"), description: text("description"), icon: text("icon") },
      "scroll" => Node::Scroll { id: text("id"), children: children("children", budget) },
      "divider" => Node::Divider,
      other => Node::Text { text: format!("(unknown element: {other})"), style: TextStyle::Small, tone: Tone::Danger },
    })
  }

  /// Calls `visit` for this element and every element below it.
  pub fn walk(&self, visit: &mut impl FnMut(&Node)) {
    visit(self);
    match self {
      Node::Column { children, .. } | Node::Row { children, .. } | Node::List { children } | Node::Scroll { children, .. } => {
        children.iter().for_each(|child| child.walk(visit))
      }
      _ => {}
    }
  }
}

impl Tone {
  /// Map a script's tone to a host palette role and fall back for unknown names.
  fn from_name(name: &str) -> Tone {
    match name {
      "muted" => Tone::Muted,
      "success" => Tone::Success,
      "danger" => Tone::Danger,
      "warning" => Tone::Warning,
      "accent" => Tone::Accent,
      _ => Tone::Normal,
    }
  }
}

impl Gap {
  /// Map a script's spacing name to a supported layout gap.
  fn from_name(name: &str) -> Gap {
    match name {
      "none" => Gap::None,
      "small" => Gap::Small,
      "large" => Gap::Large,
      _ => Gap::Medium,
    }
  }
}
