//! Checks that the palette, the menus and the keymap are described by one list of commands that agrees with itself.

use std::collections::HashSet;
use ws_ui::summaries;

#[test]
fn every_title_and_every_action_is_listed_once() {
  let commands = summaries();
  let titles: HashSet<_> = commands.iter().map(|command| command.title).collect();
  assert_eq!(titles.len(), commands.len(), "a title is used twice");
  // Two commands for one action would run the same thing under two names.
  let actions: HashSet<_> = commands.iter().map(|command| command.action.as_str()).collect();
  assert_eq!(actions.len(), commands.len(), "an action has two commands");
}

#[test]
fn no_key_is_given_to_two_commands_in_the_same_place() {
  let mut seen = HashSet::new();
  for command in summaries() {
    for (keys, context) in command.keys {
      assert!(seen.insert((keys, context)), "{keys} ({context:?}) is bound twice; {} is one of them", command.title);
    }
  }
}

#[test]
fn a_menu_item_is_placed_once_and_the_menus_keep_their_order() {
  let commands = summaries();
  let places: Vec<_> = commands.iter().filter_map(|command| command.menu).collect();
  assert_eq!(places.iter().collect::<HashSet<_>>().len(), places.len(), "a menu item is placed twice");
  // The menus list their groups in order, and the items of a group in the order of the list.
  let menu = |name: &str| {
    let mut items: Vec<_> = places.iter().filter(|(menu, _, _)| *menu == name).collect();
    items.sort_by_key(|(_, _, group)| *group);
    items.into_iter().map(|(_, label, _)| *label).collect::<Vec<_>>()
  };
  assert_eq!(menu("Product"), ["Settings…", "Check for Updates…", "Send Feedback…"]);
  assert_eq!(menu("File"), ["Add Project…", "Go to File…", "Save", "Close Tab", "Back Up Now", "Restore from a Backup…"]);
  assert_eq!(menu("View"), ["Command Palette…", "Toggle Side Panel", "Toggle Bottom Terminal", "Toggle Terminal", "Toggle Activity Log"]);
}

#[test]
fn the_commands_the_app_has_always_had_keep_their_keys() {
  let commands = summaries();
  let keys_of = |title: &str| commands.iter().find(|command| command.title == title).map(|command| command.keys.clone()).unwrap();
  assert_eq!(keys_of("Save File"), [("cmd-s", None)]);
  assert_eq!(keys_of("Go to File"), [("cmd-p", None)]);
  assert_eq!(keys_of("Command Palette"), [("cmd-shift-p", None)]);
  assert_eq!(keys_of("Quit"), [("cmd-q", None)]);
  assert_eq!(keys_of("Search in Project"), [("cmd-shift-f", Some("Input && mode == editor")), ("cmd-shift-f", None)]);
  assert_eq!(keys_of("Backup: Back Up Now"), [("cmd-shift-alt-b", None)]);
  // The same key in the terminal and in the editor does different things.
  assert_eq!(keys_of("Split Terminal Right"), [("cmd-d", Some("Terminal"))]);
  assert_eq!(keys_of("Add Next Occurrence"), [("cmd-d", Some("Input && mode == editor"))]);
}

#[test]
fn a_command_that_is_only_in_a_menu_or_on_a_key_stays_out_of_the_palette() {
  let hidden: Vec<_> = summaries().into_iter().filter(|command| !command.in_palette).map(|command| command.title).collect();
  assert_eq!(hidden, ["Command Palette", "Quit"]);
}
