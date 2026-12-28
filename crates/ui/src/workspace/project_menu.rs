//! The project menu of the title band: every project in sections (favorites, others), filtered by typing, with a star on
//! each and a way to add a project. It floats under the button like the branch menu.

use super::*;
use crate::strings::{tr, trf};
use crate::theme::Colors;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::ExternalPaths;

/// A row of a filter's choices: a box to tick and what follows it. It is shared by the activity list's two filters, the projects and
/// the statuses, which stay open while boxes are ticked.
pub(super) fn filter_row(
  id: impl Into<SharedString>,
  checked: bool,
  // What the box is called when it is read out: the words the caller puts beside it.
  label: impl Into<SharedString>,
  palette: &Colors,
) -> impl StatefulInteractiveElement + ParentElement + IntoElement {
  let id: SharedString = id.into();
  let (selected, selected_hover, hover) = (palette.selected, palette.selected_hover, palette.hover);
  h_flex()
    .id(id.clone())
    .test_support()
    .min_h_8()
    .gap_2()
    .px_3()
    .py_0p5()
    .items_center()
    .cursor_pointer()
    .when(checked, |row| row.bg(selected))
    .hover(move |row| row.bg(if checked { selected_hover } else { hover }))
    .child(Checkbox::new(SharedString::from(format!("{id}-check"))).accessibility_label(label).checked(checked))
}

/// The star of a project row: it stars the project or takes its star away without choosing the row.
fn project_favorite_button(path: &Path, favorite: bool, cx: &Context<Workspace>) -> Button {
  let label = if favorite { tr("commonRemoveFavorites") } else { tr("commonAddToFavorites") };
  let palette = colors(cx);
  let path = path.to_path_buf();
  Button::new(SharedString::from(format!("project-menu-star-{}", path.display())))
    .ghost()
    .xsmall()
    .size_6()
    .flex_none()
    .accessibility_label(label)
    .tooltip(label)
    .child(Icon::empty().path(if favorite { "icons/star-fill.svg" } else { "icons/star.svg" }).size_3().text_color(if favorite {
      palette.modified
    } else {
      // An empty star is only an offer; it stays paler than the name.
      palette.text_secondary.opacity(0.7)
    }))
    .on_click(cx.listener(move |this, _, _, cx| {
      cx.stop_propagation();
      this.toggle_favorite_project(&path, cx);
    }))
}

impl Workspace {
  /// Opens or closes the project menu; opening starts from an empty search field.
  pub(super) fn set_projects_menu(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
    self.projects_menu_open = open;
    // Only the title band's menu has a search field to start in; the activity list's is boxes to tick.
    if open && !self.projects_menu_from_column {
      self.project_filter.update(cx, |input, cx| input.set_value("", window, cx));
      // The search field is made on the next frame, so the focus is asked for after it.
      let filter = self.project_filter.clone();
      window.defer(cx, move |window, cx| filter.read(cx).focus_handle(cx).focus(window, cx));
      self.load_issue_counts(cx);
    }
    cx.notify();
  }

  /// The menu: the starred projects first, then the others. A click outside it, or Escape, closes it.
  pub(super) fn render_projects_menu(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
    if !self.projects_menu_open {
      return None;
    }
    let workspace = cx.entity();
    // The menu opens under the button that was pressed.
    let slot = if self.projects_menu_from_column { self.projects_menu_column_bounds.get() } else { self.projects_menu_bounds.get() };
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let query = self.project_filter.read(cx).value().trim().to_lowercase();
    // The two buttons are independent. The funnel of the thread column chooses which projects the activity list shows (several, "All
    // projects", "No project"); the button of the title band chooses the one project that the code and Git views show.
    let from_column = self.projects_menu_from_column;
    let chosen = if from_column { self.navigator_project_filter.clone() } else { self.projects.active.iter().cloned().collect() };
    let none_chosen = chosen.is_empty();
    let threads = super::navigator::threads_dir();
    let without_project = chosen.contains(&threads);
    let viewport = window.viewport_size();
    // Both buttons are near the top of the window, so the menu opens downward and has the room below them.
    let room = viewport.height - slot.bottom() - BAR_BORDER - MENU_GAP * 2.;
    let menu_height = room.max(MENU_LIST_MAX_HEIGHT);
    let list_height = (menu_height - px(64.)).min(PROJECT_LIST_MAX_HEIGHT);
    let visible: Vec<&Project> =
      self.navigator_projects().into_iter().filter(|project| query.is_empty() || project.name().to_lowercase().contains(&query)).collect();
    let (favorites, others): (Vec<&Project>, Vec<&Project>) = visible.into_iter().partition(|project| project.favorite);
    // One row: the star, the avatar, the name and, at the right, the open issues and the settings.
    let make_row = |project: &Project| -> AnyElement {
      let path = project.path.clone();
      let selected = chosen.contains(&path);
      let look = crate::components::avatar_look(project, false, cx);
      let workspace = workspace.clone();
      let settings = workspace.clone();
      let settings_path = path.clone();
      h_flex()
        .id(SharedString::from(format!("project-menu-{}", path.display())))
        .group("project-menu-row")
        .test_support()
        .min_h_8()
        .gap_2()
        .px_3()
        .py_0p5()
        .items_center()
        .cursor_pointer()
        .when(selected, |row| row.bg(palette.selected))
        .hover(|row| row.bg(if selected { palette.selected_hover } else { palette.hover }))
        // The activity list's menu has a box to tick where the title band's has the star.
        .child(if from_column {
          Checkbox::new(SharedString::from(format!("project-menu-check-{}", path.display())))
            .accessibility_label(trf("projectMenuShow", &[&project.name()]))
            .checked(selected)
            .into_any_element()
        } else {
          project_favorite_button(&project.path, project.favorite, cx).into_any_element()
        })
        // The project's avatar.
        .child(
          div()
            .size_5()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded_md()
            .text_xs()
            .bg(crate::theme::raised(palette.surface_alt, cx))
            .text_color(look.text)
            .when_some(look.fill, |avatar, fill| avatar.bg(fill))
            .child(look.letter),
        )
        .child(Label::new(project.name().to_owned()).flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
        // The open issues of the project's repository, when a connected account can tell.
        .children(self.issue_count(&project.path).filter(|_| !from_column).map(|count| {
          let told = SharedString::from(trf("projectMenuCountOpen", &[&count]));
          h_flex()
            .id(SharedString::from(format!("project-menu-issues-{}", project.path.display())))
            .flex_none()
            .gap_1()
            .items_center()
            .text_size(FONT_SIZE_SM)
            .text_color(theme.muted_foreground)
            .child(Icon::empty().path("icons/circle-dot.svg").size_3p5())
            .child(count)
            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(told.clone()).build(window, cx))
        }))
        // The project's settings, shown while the pointer is on the row. They are the title band's menu only; the activity list's rows are a
        // box, an avatar and a name.
        .children((!from_column).then(|| {
          div().flex_none().invisible().group_hover("project-menu-row", |gear| gear.visible()).child(
            Button::new(SharedString::from(format!("project-menu-settings-{}", settings_path.display())))
              .ghost()
              .xsmall()
              .size_6()
              .icon(Icon::empty().path("icons/settings.svg").size_3p5().text_color(theme.muted_foreground))
              .tooltip(tr("commonProjectSettings"))
              .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let path = settings_path.clone();
                settings.update(cx, |this, cx| {
                  this.projects_menu_open = false;
                  this.open_project_modal(path, window, cx);
                })
              }),
          )
        }))
        .on_click(move |_, window, cx| {
          workspace.update(cx, |this, cx| {
            if from_column {
              // The row is the box's label: it ticks or clears the project in the activity list's choice and leaves the menu open for the
              // next one. The open project stays.
              match this.navigator_project_filter.iter().position(|chosen| chosen == &path) {
                Some(at) => {
                  this.navigator_project_filter.remove(at);
                }
                None => this.navigator_project_filter.push(path.clone()),
              }
              cx.notify();
              return;
            }
            this.projects_menu_open = false;
            // The project is opened: the folder tree, the Git panel and the editor follow the choice, on the page that was showing.
            this.select_project_keeping_view(path.clone(), window, cx);
            cx.notify();
          })
        })
        .into_any_element()
    };
    let mut rows: Vec<AnyElement> = Vec::new();
    // "All projects" lifts the limit of the cards without opening a project; it stays first and is shown while the search is empty or matches it.
    if from_column && (query.is_empty() || "all projects".contains(&query)) {
      let workspace = workspace.clone();
      let selected = none_chosen;
      rows.push(
        filter_row("project-menu-all", selected, tr("commonAllProjects"), &palette)
          .child(Label::new(tr("commonAllProjects")).flex_1().min_w_0())
          .on_click(move |_, _, cx| {
            workspace.update(cx, |this, cx| {
              this.navigator_project_filter.clear();
              cx.notify();
            })
          })
          .into_any_element(),
      );
    }
    // "No project" lists the conversations that belong to none; it is chosen like a project, but opens none.
    if from_column && (query.is_empty() || tr("projectMenuNoProject").contains(&query)) {
      let workspace = workspace.clone();
      let selected = without_project;
      rows.push(
        filter_row("project-menu-none", selected, tr("commonNoProject"), &palette)
          .child(Icon::empty().path("icons/square-dashed.svg").size_4().text_color(theme.muted_foreground).flex_none())
          .child(Label::new(tr("commonNoProject")).flex_1().min_w_0())
          .on_click(move |_, _, cx| {
            workspace.update(cx, |this, cx| {
              // Like a project it is ticked or cleared, next to the others.
              let threads = super::navigator::threads_dir();
              match this.navigator_project_filter.iter().position(|chosen| chosen == &threads) {
                Some(at) => {
                  this.navigator_project_filter.remove(at);
                }
                None => this.navigator_project_filter.push(threads),
              }
              cx.notify();
            })
          })
          .into_any_element(),
      );
    }
    // The title band's menu groups the projects that are not starred by category; the activity list's stays a flat list of boxes.
    let categories: &[ws_storage::Category] = if from_column { &[] } else { &self.projects.categories };
    let grouped = |project: &&Project| categories.iter().any(|category| project.category.as_ref() == Some(&category.id));
    let (grouped_projects, others): (Vec<&Project>, Vec<&Project>) = others.into_iter().partition(grouped);
    let section = |label: &'static str, projects: Vec<&Project>, rows: &mut Vec<AnyElement>| {
      if projects.is_empty() {
        return;
      }
      rows.push(
        Label::new(label)
          .px_3()
          .pt_2()
          .text_size(FONT_SIZE_SM)
          .font_weight(FontWeight::SEMIBOLD)
          .text_color(theme.muted_foreground)
          .into_any_element(),
      );
      rows.extend(projects.into_iter().map(&make_row));
    };
    section(tr("commonFavorites"), favorites, &mut rows);
    for category in categories {
      let inside: Vec<&Project> = grouped_projects.iter().copied().filter(|project| project.category.as_ref() == Some(&category.id)).collect();
      // An empty category stays listed, so that it can be renamed or deleted, but not among search results.
      if inside.is_empty() && !query.is_empty() {
        continue;
      }
      rows.push(self.category_row(category, cx));
      // A search looks into folded categories too.
      if !category.collapsed || !query.is_empty() {
        rows.extend(inside.into_iter().map(&make_row));
      }
    }
    section(tr("projectMenuOtherProjects"), others, &mut rows);
    let add = {
      let workspace = workspace.clone();
      Button::new("project-menu-add").outline().label(tr("commonAdd")).on_click(move |_, window, cx| {
        workspace.update(cx, |this, cx| {
          this.projects_menu_open = false;
          cx.notify();
        });
        window.dispatch_action(Box::new(AddProject), cx);
      })
    };
    let panel = v_flex()
      // Without the search field, the issues and the settings the activity list's menu needs less room.
      .w(if from_column { px(240.) } else { MENU_WIDTH })
      .max_h(menu_height)
      // The search and the way to add a project belong to the title band's menu; the activity list's is only boxes to tick.
      .children((!from_column).then(|| {
        h_flex()
          .flex_none()
          .gap_2()
          .items_center()
          .p_3()
          .child(div().flex_1().child(crate::components::soft_input(&self.project_filter, cx)))
          .child(add)
      }))
      // The Kit draws the scrollbar inside the list when the rows overflow.
      .child(
        div().id("project-menu-list").max_h(list_height).overflow_y_scrollbar().child(
          v_flex()
            .py_2()
            .when(rows.is_empty(), |list| list.child(Label::new(tr("projectMenuNoMatching")).px_3().py_1().text_color(theme.muted_foreground)))
            .children(rows),
        ),
      );
    Some(
      deferred(
        div()
          .absolute()
          .inset_0()
          .occlude()
          .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.set_projects_menu(false, window, cx)))
          // A file dragged in from another app closes the menu: this layer covers the window, so the message box under it could not
          // take the drop. The drag is heard wherever the pointer is, before anything is released.
          .on_drag_move(cx.listener(|this, _: &DragMoveEvent<ExternalPaths>, window, cx| this.set_projects_menu(false, window, cx)))
          .child(
            div()
              .id("projects-menu")
              .occlude()
              .absolute()
              .left(slot.left())
              // The title band's button has the band's border under it; the column's button does not.
              .top(slot.bottom() + if from_column { MENU_GAP } else { BAR_BORDER + MENU_GAP })
              .bg(colors(cx).background)
              .border_1()
              .border_color(theme.border)
              .rounded_md()
              .shadow_lg()
              .overflow_hidden()
              .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
              .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                  this.set_projects_menu(false, window, cx);
                  cx.stop_propagation();
                }
              }))
              .child(panel),
          ),
      )
      .with_priority(1)
      .into_any_element(),
    )
  }
}
