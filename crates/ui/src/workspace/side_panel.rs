//! What the panel at the right holds. Every conversation has a panel of its own, and so has each message being written for a new one:
//! whether it is open, its tabs and the one on screen never follow the user into another.

use super::beside::Beside;
use super::side_views::SideView;
use super::*;

/// Whose a panel is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum SideOwner {
  /// A conversation, by its id.
  Chat(String),
  /// A new conversation being written, by the id of its draft; `None` while nothing is written yet.
  Draft(Option<String>),
}

/// The state of one panel. Its shells, pages and views are kept where those live, tagged with the same owner.
#[derive(Default)]
pub(super) struct SidePanel {
  /// The panel is on screen beside its conversation.
  pub open: bool,
  /// It takes the whole width of the conversation's place.
  pub maximized: bool,
  /// The shell and the page on screen.
  pub shell: Option<EntityId>,
  pub browser: Option<EntityId>,
  /// The view (changes or code) chosen last.
  pub view: Option<SideView>,
  /// The devices have a tab here.
  pub devices: bool,
  /// What had a tab when the devices got theirs.
  pub device_before: HashSet<EntityId>,
  /// The tab moved into a second panel beside this one.
  pub beside: Option<Beside>,
}

/// One shell of a panel.
#[derive(Clone)]
pub(super) struct SideShell {
  pub owner: SideOwner,
  /// The project it was started in: a new conversation can be moved to another one, whose shells are others.
  pub root: PathBuf,
  pub terminal: Entity<Terminal>,
}

impl Workspace {
  /// Whose panel is on screen: `None` where there is no conversation.
  pub(super) fn side_owner(&self, cx: &App) -> Option<SideOwner> {
    match (&self.shown_chat, &self.composer) {
      (Some(chat), _) => Some(SideOwner::Chat(chat.read(cx).conversation.id.clone())),
      (None, Some(composer)) => Some(SideOwner::Draft(composer.draft.clone())),
      (None, None) => None,
    }
  }

  /// The panel on screen, once something was done with it.
  pub(super) fn side(&self, cx: &App) -> Option<&SidePanel> {
    self.side_panels.get(&self.side_owner(cx)?)
  }

  /// The panel on screen, to change it; made when first asked for.
  pub(super) fn side_mut(&mut self, cx: &App) -> Option<&mut SidePanel> {
    let owner = self.side_owner(cx)?;
    Some(self.side_panels.entry(owner).or_default())
  }

  /// Whether the conversation on screen, or the one being written, has its panel open.
  pub(super) fn side_open(&self, cx: &App) -> bool {
    self.side(cx).is_some_and(|side| side.open)
  }

  /// Opens or closes the panel on screen. A closed one is not maximized when it comes back.
  pub(super) fn set_side_open(&mut self, open: bool, cx: &mut Context<Self>) {
    if let Some(side) = self.side_mut(cx) {
      side.open = open;
      side.maximized &= open;
      // The diff may be older than what another conversation did since it was last on screen.
      self.reload_side_diff(cx);
      cx.notify();
    }
  }

  /// Hands a panel on, when what it belongs to gets another name: the first words make a draft, and sending makes a conversation.
  pub(super) fn move_side(&mut self, from: &SideOwner, to: SideOwner) {
    if let Some(panel) = self.side_panels.remove(from) {
      self.side_panels.insert(to.clone(), panel);
    }
    for shell in self.side_shells.iter_mut().filter(|shell| shell.owner == *from) {
      shell.owner = to.clone();
    }
    for tab in self.browsers.iter_mut().filter(|tab| tab.owner.as_ref() == Some(from)) {
      tab.owner = Some(to.clone());
    }
    self.side_views.move_owner(from, &to);
  }

  /// Releases the panel of a conversation or draft that is gone, with everything in it.
  pub(super) fn drop_side(&mut self, owner: &SideOwner, cx: &mut App) {
    self.side_panels.remove(owner);
    self.side_shells.retain(|shell| shell.owner != *owner);
    self.browsers.retain(|tab| {
      let kept = tab.owner.as_ref() != Some(owner);
      // The native view goes off screen at once, not when the entity is dropped.
      if !kept {
        tab.view.read(cx).set_visible(false);
        if let super::browser_pane::BrowserPlace::Window(handle) = tab.place {
          cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
          });
        }
      }
      kept
    });
    self.side_views.drop_owner(owner);
  }

  /// Gives a new thread a panel of its own, closed: the one of an earlier message that was never written goes. A shell with a
  /// command still running is not ended behind the user's back; then the panel is only closed.
  pub(super) fn reset_unwritten_side(&mut self, cx: &mut App) {
    let owner = SideOwner::Draft(None);
    if self.side_shells.iter().any(|shell| shell.owner == owner && shell.terminal.read(cx).has_foreground_job()) {
      if let Some(panel) = self.side_panels.get_mut(&owner) {
        (panel.open, panel.maximized) = (false, false);
      }
    } else {
      self.drop_side(&owner, cx);
    }
  }
}
