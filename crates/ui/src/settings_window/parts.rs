//! The blocks of the Settings pages. Each is a group of the Kit's page, so the list on the left names the titled ones under their page
//! and can jump to them. A block's content is built only when the Kit draws it, which keeps pages that are not shown free.

use super::{Page, SettingsWindow, PAGE_WIDTH};
use crate::agent_accounts::AgentAccountsPage;
use crate::agent_settings::AgentSettings;
use crate::strings::tr;
use gpui_kit::{
  component::setting::{SettingGroup, SettingItem},
  *,
};

/// One block of a page.
#[derive(Clone, Copy)]
pub(super) enum Part {
  Updates,
  Language,
  Notifications,
  Power,
  Behavior,
  Tools,
  Links,
  ColorScheme,
  Themes,
  WindowLook,
  Typography,
  Panels,
  PanelParts,
  Reading,
  Shell,
  History,
  Files,
  Messages,
  AfterTurn,
  Issues,
  Network,
  Inherited,
  Access,
  ComputerState,
  ComputerPermissions,
  AppSnap,
  AppSnapPermissions,
  MobileAccess,
  MobilePair,
  MobileTerminals,
  MobileFolders,
  MobilePreviews,
  /// A page that is a single block of its own.
  Whole(Page),
}

impl Part {
  /// The heading over the block, which also names it in the list; none for a block that needs none.
  fn title(self) -> Option<&'static str> {
    let key = match self {
      Self::Updates => "generalUpdates",
      Self::Language => "commonLanguage",
      Self::Notifications => "commonNotifications",
      Self::Power => "generalPower",
      Self::Behavior => "advancedBehavior",
      Self::Tools => "advancedTools",
      Self::ColorScheme => "appearanceColorScheme",
      Self::Themes => "appearanceThemes",
      Self::WindowLook => "appearanceWindow",
      Self::Typography => "appearanceTypography",
      Self::Panels => "layoutPanels",
      Self::PanelParts => "layoutParts",
      Self::Reading => "generalDisplay",
      Self::Shell => return Some("Shell"),
      Self::History => "commonHistory",
      Self::Files => "commonFiles2",
      Self::Messages => "generalMessages",
      Self::AfterTurn => "generalAfterEachTurn",
      Self::Issues => "commonIssues",
      Self::Network => "privacyNetwork",
      Self::Inherited => "privacyInherited",
      Self::Access => "privacyAccess",
      Self::ComputerPermissions | Self::AppSnapPermissions => "systemPermissions",
      Self::MobilePair => "mobilePair",
      Self::MobileTerminals => "mobileTerminals",
      Self::MobileFolders => "mobileFolders",
      Self::MobilePreviews => "mobilePreviews",
      Self::Links | Self::ComputerState | Self::AppSnap | Self::MobileAccess | Self::Whole(_) => return None,
    };
    Some(tr(key))
  }

  /// The block as a group of the Kit's page, found by the search through `words`.
  pub(super) fn group(self, view: WeakEntity<SettingsWindow>, words: SharedString) -> SettingGroup {
    let item = SettingItem::render(move |_, window, cx| {
      let content = view.update(cx, |view, cx| view.part(self, window, cx)).unwrap_or_else(|_| div().into_any_element());
      div().w_full().child(content)
    })
    .keywords([words]);
    // Rows stay easy to read in a wide window, in a column in the middle of it. The group carries the width, so that its title
    // moves with its cards.
    let group = SettingGroup::new().w_full().max_w(PAGE_WIDTH).mx_auto().item(item);
    match self.title() {
      Some(title) => group.title(title),
      None => group,
    }
  }
}

impl SettingsWindow {
  /// The blocks of `page`, in the order they show. Those with nothing to show are left out, so the list never names them.
  pub(super) fn parts(&self, page: Page, cx: &App) -> Vec<Part> {
    match page {
      // Updates come first: "Check for Updates" opens this page and its answer has to be in sight.
      Page::General => [
        Some(Part::Updates),
        Some(Part::Language),
        Some(Part::Notifications),
        crate::keep_awake::SUPPORTED.then_some(Part::Power),
        Some(Part::Behavior),
        Some(Part::Tools),
        // A build that has no repository has nowhere to link to.
        ws_updater::repository_slug().map(|_| Part::Links),
      ]
      .into_iter()
      .flatten()
      .collect(),
      Page::Appearance => vec![Part::ColorScheme, Part::Themes, Part::WindowLook, Part::Typography],
      Page::Layout => vec![Part::Panels, Part::PanelParts],
      Page::Conversations => vec![Part::Reading],
      Page::Terminal => vec![Part::Shell, Part::History],
      Page::Editor => vec![Part::Files],
      Page::Commits => vec![Part::Messages, Part::AfterTurn, Part::Issues],
      Page::Privacy => vec![Part::Network, Part::Inherited, Part::Access],
      Page::ComputerUse => vec![Part::ComputerState, Part::ComputerPermissions],
      Page::AppSnap => vec![Part::AppSnap, Part::AppSnapPermissions],
      // The rest of the page appears once there is a code to pair with.
      Page::Mobile if cx.try_global::<crate::remote::RemoteAccess>().and_then(crate::remote::RemoteAccess::pairing).is_some() => {
        vec![Part::MobileAccess, Part::MobilePair, Part::MobileTerminals, Part::MobileFolders, Part::MobilePreviews]
      }
      Page::Mobile => vec![Part::MobileAccess],
      _ => vec![Part::Whole(page)],
    }
  }

  /// Build the content of one block.
  fn part(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
    match part {
      Part::Updates => self.updates_card(cx).into_any_element(),
      Part::Language => self.language_card(cx).into_any_element(),
      Part::Notifications => self.notifications_card(cx).into_any_element(),
      Part::Power => self.power_card(cx).into_any_element(),
      Part::Behavior => self.behavior_card(cx).into_any_element(),
      Part::Tools => self.tools_card(cx).into_any_element(),
      Part::Links => div().children(self.project_links(cx)).into_any_element(),
      Part::ColorScheme => self.color_schemes(cx).into_any_element(),
      Part::Themes => self.themes(cx).into_any_element(),
      Part::WindowLook => self.window_card(cx).into_any_element(),
      Part::Typography => self.fonts_card(cx).into_any_element(),
      Part::Panels => self.panels_card(cx).into_any_element(),
      Part::PanelParts => self.parts_card(cx).into_any_element(),
      Part::Reading => self.reading_card(cx).into_any_element(),
      Part::Shell => self.shell_card(cx).into_any_element(),
      Part::History => self.history_card(cx).into_any_element(),
      Part::Files => self.files_card(cx).into_any_element(),
      Part::Messages => self.messages_card(cx).into_any_element(),
      Part::AfterTurn => self.turns_card(cx).into_any_element(),
      Part::Issues => self.issues_card(cx).into_any_element(),
      Part::Network => self.network_card(cx).into_any_element(),
      Part::Inherited => self.inherited_card(cx).into_any_element(),
      Part::Access => self.access_card(cx).into_any_element(),
      Part::ComputerState => self.computer_state_card(cx).into_any_element(),
      Part::ComputerPermissions => self.computer_permissions_card(cx).into_any_element(),
      Part::AppSnap => self.app_snap_card(cx).into_any_element(),
      Part::AppSnapPermissions => self.app_snap_permissions_card(cx).into_any_element(),
      Part::MobileAccess => self.mobile_access_card(cx).into_any_element(),
      Part::MobilePair => div().children(self.mobile_pair_card(cx)).into_any_element(),
      Part::MobileTerminals => self.phone_terminals(cx).into_any_element(),
      Part::MobileFolders => self.project_folders(cx).into_any_element(),
      Part::MobilePreviews => self.shared_servers(cx).into_any_element(),
      Part::Whole(page) => self.whole_page(page, window, cx),
    }
  }

  /// Build a page that is one block, making its view the first time it is drawn.
  fn whole_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
    match page {
      Page::Agents => {
        let model = self.store.0.clone();
        self.agents.get_or_insert_with(|| cx.new(|cx| AgentSettings::new(model, cx))).clone().into_any_element()
      }
      Page::AgentAccounts => {
        let (model, workspace) = (self.store.0.clone(), self.workspace.clone());
        self.agent_accounts.get_or_insert_with(|| cx.new(|cx| AgentAccountsPage::new(model, workspace, cx))).clone().into_any_element()
      }
      // Empty for the one frame until the view is made.
      Page::Usage => self.usage.clone().map_or_else(|| div().into_any_element(), IntoElement::into_any_element),
      Page::Shortcuts => {
        self.shortcuts.get_or_insert_with(|| cx.new(|cx| super::shortcuts::ShortcutList::new(window, cx))).clone().into_any_element()
      }
      Page::LanguageServers => self.language_servers.clone().into_any_element(),
      Page::ProjectsFolder => self.projects_folder_page(cx).into_any_element(),
      Page::Profiles => self.profiles.clone().into_any_element(),
      Page::Accounts => self.accounts.clone().into_any_element(),
      Page::Secrets => self.secrets.clone().into_any_element(),
      Page::Trust => self.trust.clone().into_any_element(),
      Page::Backup => self.backup.clone().into_any_element(),
      _ => self.made_view(window, cx),
    }
  }
}
