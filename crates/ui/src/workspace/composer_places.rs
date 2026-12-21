//! The row under the message box: the project and its folder or a new worktree at the left, and the branch at the right.

use super::{composer::Composer, *};
use crate::{activity_state::age, project_setup::SetupMode};
use gpui_kit::component::input::Input;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use ws_git::BranchEntry;

/// The two places a conversation can work in: a label, what it means, an icon and whether it is a new worktree.
const PLACES: [(&str, &str, &str, bool); 2] = [
  ("Worktree", "Its own branch and copy of the files", "icons/git-fork.svg", true),
  ("Local", "The project's folder: files and branch are shared", "icons/laptop.svg", false),
];

/// A soft pill with a caret, larger than the Kit's small size, so that the choices under the box are easy to hit: a faint fill and
/// edge, and the Kit's own hover.
fn chip(id: &'static str, cx: &App) -> Button {
  let palette = colors(cx);
  Button::new(id)
    .ghost()
    .h_9()
    .px_3()
    .rounded_lg()
    .border_1()
    .border_color(palette.border)
    // Drawn the way it looks under the pointer, so that it reads as a control before it is touched.
    .bg(palette.hover)
    .text_color(palette.text)
    .dropdown_caret(true)
}

impl Workspace {
  /// The choices about where the conversation runs.
  pub(super) fn render_places(&self, composer: &Composer, cx: &mut Context<Self>) -> AnyElement {
    let workspace = cx.entity();
    let projects: Vec<(PathBuf, String)> = self.navigator_projects().into_iter().map(|project| (project.path.clone(), project.name())).collect();
    let name = self.projects.projects.iter().find(|project| project.path == composer.project).map(Project::name).unwrap_or_default();
    let project = chip("composer-project", cx).icon(Icon::new(IconName::Folder)).label(name).dropdown_menu({
      let (workspace, current) = (workspace.clone(), composer.project.clone());
      move |mut menu, _, _| {
        for (path, name) in &projects {
          let (workspace, path) = (workspace.clone(), path.clone());
          menu = menu.item(
            PopupMenuItem::new(name.clone())
              .checked(current == path)
              .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.open_composer(path.clone(), window, cx))),
          );
        }
        let entry = |label: &'static str, icon: &'static str, mode: SetupMode| {
          let workspace = workspace.clone();
          PopupMenuItem::new(label)
            .icon(Icon::empty().path(icon))
            .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.show_project_setup(Some(mode), window, cx)))
        };
        menu.separator().item(entry("Open folder…", "icons/folder-input.svg", SetupMode::Import)).item(entry(
          "Clone from URL…",
          "icons/git-fork.svg",
          SetupMode::Clone,
        ))
      }
    });

    let worktree = composer.worktree;
    let (label, icon) = if worktree { ("Worktree", "icons/git-fork.svg") } else { ("Local", "icons/laptop.svg") };
    let place = chip("composer-place", cx).icon(Icon::empty().path(icon)).label(label).dropdown_menu({
      let workspace = workspace.clone();
      move |mut menu, _, _| {
        for (label, meaning, icon, choice) in PLACES {
          let workspace = workspace.clone();
          let item = PopupMenuItem::element(move |_, cx| {
            let muted = cx.theme().muted_foreground;
            v_flex().w_64().py_1().child(label).child(div().text_xs().text_color(muted).child(meaning))
          });
          menu = menu.item(item.icon(Icon::empty().path(icon)).checked(worktree == choice).on_click(move |_, _, cx| {
            workspace.update(cx, |this, cx| {
              if let Some(composer) = &mut this.composer {
                composer.worktree = choice;
              }
              cx.notify();
            })
          }));
        }
        menu
      }
    });

    // The project and the place at the left, the branch at the right, in the width of the message box.
    h_flex()
      .w_full()
      .max_w(rems(40.))
      .gap_2()
      .items_center()
      .justify_between()
      .child(h_flex().gap_2().items_center().child(project).child(place))
      .children(self.render_branch_choice(composer, cx))
      .into_any_element()
  }

  /// The branch chip and its searchable list: the default branch first, then the others by their latest commit.
  fn render_branch_choice(&self, composer: &Composer, cx: &mut Context<Self>) -> Option<AnyElement> {
    let current = match &self.git {
      Some(git) if self.projects.active.as_ref() == Some(&composer.project) => Some(git.branch.clone()),
      _ => self.project_branches.get(&composer.project).cloned(),
    };
    let chosen = composer.base.clone().filter(|_| composer.worktree).or(current)?;
    let workspace = cx.entity();
    let search = self.composer_branch_search.clone();
    let wanted = search.read(cx).value().trim().to_lowercase();
    let shown: Vec<BranchEntry> = composer.branches.iter().filter(|entry| entry.name.to_lowercase().contains(&wanted)).cloned().collect();
    let worktree = composer.worktree;
    let trigger = chip("composer-branch", cx).icon(Icon::empty().path("icons/git-branch.svg")).label(chosen.clone());
    let popover = gpui_kit::component::popover::Popover::new("composer-branches")
      .trigger(trigger)
      .open(composer.branch_open)
      .on_open_change({
        let workspace = workspace.clone();
        move |open, _, cx| {
          let open = *open;
          workspace.update(cx, |this, cx| {
            if let Some(composer) = &mut this.composer {
              composer.branch_open = open;
            }
            cx.notify();
          })
        }
      })
      .content(move |_, _, cx| {
        let muted = cx.theme().muted_foreground;
        // Another branch is only a starting point for a new worktree: the project's folder is never switched from here.
        if !worktree {
          return v_flex().w_72().child(Label::new("Choose Worktree to start from another branch").text_color(muted)).into_any_element();
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
        let row = |entry: &BranchEntry| {
          let (workspace, name) = (workspace.clone(), entry.name.clone());
          let when = entry.time.map(|time| age(Duration::from_secs(now.saturating_sub(time.max(0) as u64))));
          h_flex()
            .id(SharedString::from(format!("composer-branch-{}", entry.name)))
            .h_8()
            .flex_none()
            .px_2()
            .gap_2()
            .items_center()
            .rounded_md()
            .cursor_pointer()
            .hover(|row| row.bg(colors(cx).hover))
            .child(Icon::empty().path("icons/git-branch.svg").size_3p5().text_color(muted))
            .child(Label::new(entry.name.clone()).flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
            .children(when.map(|when| Label::new(when).text_xs().text_color(muted)))
            .when(chosen == entry.name, |row| row.child(Icon::new(IconName::Check).size_3p5()))
            .on_click(move |_, _, cx| {
              workspace.update(cx, |this, cx| {
                if let Some(composer) = &mut this.composer {
                  composer.base = Some(name.clone());
                  composer.branch_open = false;
                }
                cx.notify();
              })
            })
        };
        let heading = |text: &'static str| Label::new(text).px_2().pt_1().text_xs().text_color(muted);
        let (defaults, others): (Vec<&BranchEntry>, Vec<&BranchEntry>) = shown.iter().partition(|entry| entry.default);
        v_flex()
          .w_80()
          .gap_1()
          .child(Input::new(&search).prefix(Icon::empty().path("icons/search.svg").size_4()))
          .child(
            v_flex()
              .id("composer-branch-list")
              .max_h_72()
              .overflow_y_scroll()
              .when(!defaults.is_empty(), |list| list.child(heading("Default")).children(defaults.into_iter().map(&row)))
              .when(!others.is_empty(), |list| list.child(heading("Recent")).children(others.into_iter().map(&row)))
              .when(shown.is_empty(), |list| list.child(heading("No branch matches"))),
          )
          .into_any_element()
      });
    Some(popover.into_any_element())
  }
}
