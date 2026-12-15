//! The title band's favorite projects and the project rail.

use super::*;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::separator::Separator;
use gpui_kit::component::ElementExt as _;

/// How long a project tab takes to glide to its place after a swap.
pub(super) const TAB_SLIDE: Duration = Duration::from_millis(180);

impl Workspace {
  /// Lay out favorite projects in the title band and attach their switch controls.
  pub(super) fn render_favorite_projects(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let palette = colors(cx);
    let theme = cx.theme().clone();
    let workspace = cx.entity();
    // Favorites come first in their saved order; the open project that is outside favorites, the most recently opened, comes last.
    let open = self.projects.active.as_ref();
    let unstarred = self.projects.projects.iter().find(|project| !project.favorite && open == Some(&project.path));
    let mut tabs: Vec<_> = self
      .projects
      .favorites()
      .chain(unstarred)
      .map(|project| {
        let starred = project.favorite;
        let path = project.path.clone();
        let selected = self.projects.active.as_ref() == Some(&path);
        let look = avatar_look(project, selected, cx);
        // The simulator can preview each indicator independently without changing a repository or starting a command.
        let simulated = ws_simulations::is_active(cx) && selected;
        let status = if simulated {
          Some(ProjectStatus { changed: usize::from(self.simulation_project_marks[0]), push: self.simulation_project_marks[1] })
        } else {
          self.status_of(&path)
        };
        let terminal_active = if simulated { self.simulation_project_marks[2] } else { self.project_has_terminal_activity(&path, cx) };
        let workspace = workspace.clone();
        let held = self.dragged_tab.as_ref() == Some(&path) && cx.has_active_drag();
        let picked_up = workspace.clone();
        let picked = path.clone();
        let target = path.clone();
        let swapper = workspace.clone();
        let menu_workspace = workspace.clone();
        let menu_path = path.clone();
        let bounds_slot = self.tab_bounds.clone();
        let slide = self.tab_slides.get(&path).copied();
        let bounds_key = path.clone();
        let outline = theme.primary;
        // The tab shows the project's icon, when it has one, and its name; the marks of its status follow the name.
        let button = project_bar_button(SharedString::from(format!("favorite-project-{}", path.display())), selected, cx)
          .h_10()
          // Keep the tab width stable when the active project changes.
          .px_3()
          // The tabs are square blocks, selected or hovered.
          .rounded_none()
          .child(
            h_flex()
              .gap_2()
              .items_center()
              .when_some(look.icon.clone(), |row, icon| {
                row.child(Icon::empty().path(icon).size_5().text_color(if selected { palette.explorer_selected_text } else { look.text }))
              })
              .child(
                Label::new(project.name())
                  .when(selected, |label| label.text_color(palette.explorer_selected_text))
                  .min_w_0()
                  .font_weight(FontWeight::SEMIBOLD)
                  .overflow_hidden()
                  .whitespace_nowrap()
                  .text_ellipsis(),
              )
              // Keep status indicators together with consistent spacing beside the project name.
              .child(
                h_flex()
                  .items_center()
                  .gap_1()
                  .children(project_status_marks("favorite", &path, status.as_ref(), false, cx))
                  .when(terminal_active, |row| row.child(terminal_activity_icon(cx))),
              ),
          )
          .when(terminal_active, |button| button.tooltip("Terminal command running"))
          .on_click({
            let path = path.clone();
            move |_, window, cx| workspace.update(cx, |this, cx| this.select_project(path.clone(), window, cx))
          });
        // Dragging a tab past the middle of its neighbor swaps them at once, like the tabs of a browser.
        let tab = div()
          .id(SharedString::from(format!("favorite-drag-{}", path.display())))
          .relative()
          .on_prepaint(move |bounds, _, _| {
            bounds_slot.borrow_mut().insert(bounds_key.clone(), bounds);
          })
          // The tab itself slides along the bar, so nothing follows the pointer up or down. The tab that is held gets an outline.
          .when(held, |tab| tab.child(div().absolute().inset_0().border_1().border_color(outline)))
          .on_drag(DraggedProjectTab(path.clone()), move |_, _, _, cx| {
            picked_up.update(cx, |this, _| this.dragged_tab = Some(picked.clone()));
            cx.new(|_| NoDragPreview)
          })
          .on_drag_move::<DraggedProjectTab>(move |event, _, cx| {
            // The tabs touch each other, so a swap leaves no gap to account for.
            let gap = px(0.);
            let center = event.bounds.center().x;
            let dragged = event.drag(cx).0.clone();
            if dragged == target || !event.bounds.contains(&event.event.position) {
              return;
            }
            let pointer = event.event.position.x;
            // Only swap once the pointer has crossed the middle of the target, toward the side the dragged tab came from.
            let _ = center;
            let (dragged, target) = (dragged, target.clone());
            swapper.update(cx, |this, cx| {
              let position = |path: &Path| this.projects.projects.iter().position(|project| project.path == path);
              let starred = |path: &Path| this.projects.projects.iter().any(|project| project.path == path && project.favorite);
              // The tab of an open project that is not starred has no place among the starred ones.
              if !starred(&dragged) || !starred(&target) {
                return;
              }
              if let (Some(from), Some(to)) = (position(&dragged), position(&target)) {
                let crossed = if from < to { pointer > center } else { pointer < center };
                if crossed {
                  this.swap_projects(&dragged, &target, gap, cx);
                }
              }
            });
          })
          .child(button)
          .context_menu(move |menu, _, _| {
            let (workspace, path) = (menu_workspace.clone(), menu_path.clone());
            menu.item(
              PopupMenuItem::new(if starred { "Remove from favorites" } else { "Add to favorites" })
                .icon(Icon::empty().path("icons/star.svg"))
                .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.toggle_favorite(&path, window, cx))),
            )
          });
        // After a swap the tab starts where it was and glides to its place.
        match slide {
          Some((shift, swap)) => tab
            .with_animation(
              SharedString::from(format!("favorite-slide-{}-{swap}", path.display())),
              Animation::new(TAB_SLIDE).with_easing(ease_out_quint()),
              move |tab, delta| tab.left(px(shift * (1. - delta))),
            )
            .into_any_element(),
          None => tab.into_any_element(),
        }
      })
      .collect();
    // Separate the temporary tab, which comes last, from the favorites only when both are present.
    if unstarred.is_some() && tabs.len() > 1 {
      let last = tabs.len() - 1;
      tabs.insert(last, Separator::vertical().w_px().h_5().flex_none().color(palette.border).into_any_element());
    }
    tabs
  }

  /// The left rail keeps the activity buttons at the top and the update, log and profile controls at the bottom.
  pub(super) fn render_project_rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    v_flex()
      .h_full()
      .flex_none()
      .w(PROJECT_RAIL_WIDTH)
      .items_center()
      .bg(palette.rail)
      .border_r_1()
      .border_color(palette.border)
      .pb_2()
      .gap_2()
      // A long list of extension buttons scrolls independently so the profile stays reachable.
      .child(div().id("activity-buttons").flex_1().min_h_0().w_full().overflow_y_scroll().child(self.render_activity_row(cx)))
      // Keep the update visible below the scrollable activities and above the profile.
      .child(
        v_flex()
          .flex_none()
          .items_center()
          .gap_1()
          .children(self.render_update_button(cx))
          .children(self.render_activity_button(cx))
          .child(self.render_profile_picker(cx)),
      )
  }
}
