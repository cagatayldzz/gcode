//! Native menus for the menu bar and Dock icon.

use crate::strings::{tr, trf};
use crate::{command_catalog, AddProfile, EditProfiles, OpenRecentFile, OpenRecentProject, Quit, SwitchProfile, ViewOnHost};
use gpui_kit::{component::input, *};
use ws_storage::{Profile, RecentEntry, RecentList};

/// Build the native profile menu item with its current selection state.
fn profile_item(profile: &Profile) -> MenuItem {
  MenuItem::action(profile.name.clone(), SwitchProfile { id: profile.id.clone() })
}

/// How many recent files and projects the Dock menu lists together, and the fewest projects it shows when there are that many.
const DOCK_RECENT: usize = 10;
const DOCK_MIN_PROJECTS: usize = 5;

/// Resolve the display name needed for a native menu entry.
fn name_of(entry: &RecentEntry) -> String {
  entry.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| entry.path.display().to_string())
}

/// Build the Dock menu from profiles and their recent items.
pub(crate) fn dock_menu(profiles: &[Profile], recent: &RecentList) -> Vec<MenuItem> {
  // What is gone from the disk is not offered.
  let present = |entries: &[RecentEntry]| entries.iter().filter(|entry| entry.path.exists()).cloned().collect::<Vec<_>>();
  let present = RecentList { files: present(&recent.files), projects: present(&recent.projects) };
  let (files, projects) = present.menu_entries(DOCK_RECENT, DOCK_MIN_PROJECTS);
  let files: Vec<MenuItem> = files
    .iter()
    .map(|entry| {
      MenuItem::action(
        format!("\u{1F4C4}  {}", name_of(entry)),
        OpenRecentFile { profile: entry.profile.clone(), path: entry.path.to_string_lossy().into_owned() },
      )
    })
    .collect();
  let projects: Vec<MenuItem> = projects
    .iter()
    .map(|entry| {
      MenuItem::action(
        format!("\u{1F4C1}  {}", name_of(entry)),
        OpenRecentProject { profile: entry.profile.clone(), path: entry.path.to_string_lossy().into_owned() },
      )
    })
    .collect();
  let mut menu = Vec::new();
  for group in [files, projects] {
    if !group.is_empty() {
      menu.extend(group);
      menu.push(MenuItem::separator());
    }
  }
  menu.push(MenuItem::action(tr("commonProfiles"), NoAction).disabled(true));
  menu.extend(profiles.iter().map(profile_item));
  menu
}

/// The menus. `host` names the service of the open project's remote ("GitHub", "GitLab", "Azure DevOps", or a host name): the
/// Repository menu offers to open the repository there; without a remote that item is disabled.
/// The Profiles menu lists `profiles`, with a check by `current`, the one the window in front shows.
pub fn menus(host: Option<&str>, profiles: &[Profile], current: &str) -> Vec<Menu> {
  let view = match host {
    Some(host) => trf("menusViewOnHost", &[&host]),
    None => tr("menusViewOnHost2").to_string(),
  };
  vec![
    // The items that are commands come from the catalog, with the place it gives them; the rest is dynamic.
    Menu::new(ws_product::NAME).items(
      command_catalog::menu_items("Product")
        .into_iter()
        .chain([MenuItem::separator(), MenuItem::action(trf("menusQuit", &[&ws_product::NAME]), Quit)]),
    ),
    Menu::new(tr("commonFile")).items(command_catalog::menu_items("File")),
    // macOS gives a native view, such as the browser's page, copy and paste only through these items: each sends the system's
    // own command to whatever has the keyboard, and reaches the application's action when that is the window itself.
    Menu::new(tr("commonEdit")).items([
      MenuItem::os_action(tr("commonCut"), input::Cut, OsAction::Cut),
      MenuItem::os_action(tr("commonCopy"), input::Copy, OsAction::Copy),
      MenuItem::os_action(tr("commonPaste"), input::Paste, OsAction::Paste),
      MenuItem::separator(),
      MenuItem::os_action(tr("commonSelectAll"), input::SelectAll, OsAction::SelectAll),
    ]),
    Menu::new(tr("commonView")).items(command_catalog::menu_items("View")),
    Menu::new(tr("commonRepository")).items([MenuItem::action(view, ViewOnHost).disabled(host.is_none())]),
    Menu::new(tr("commonProfiles")).items(profiles.iter().map(|profile| profile_item(profile).checked(profile.id == current)).chain([
      MenuItem::separator(),
      MenuItem::action(tr("commonEditEllipsis"), EditProfiles),
      MenuItem::action(tr("menusAddProfile"), AddProfile),
    ])),
  ]
}
