//! The Backup page of Settings: what the last backup was, what is set up and what is not, then where backups are kept (a cloud folder
//! in one press, with the access checked), the copy in R2, when backups run and what they hold. Every choice is written to `backup_settings.json` as soon as it is made.

use crate::settings_window::look::{badge, tile};
use crate::strings::{tr, trf};
use crate::{
  backup_service::{BackupEvent, BackupService},
  components::{choice_menu, icon_tile},
  components::{display_path, size_label},
  settings_window::{card, row, section},
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::component::input::{InputEvent, NumberInput, NumberInputEvent, StepAction};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::InputState,
    label::Label,
    spinner::Spinner,
    switch::Switch,
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _,
  },
  *,
};
use std::{path::PathBuf, rc::Rc};
use ws_hosting::secrets_backup::{forget_schedule_password, remember_schedule_password, schedule_password, schedule_store};
use ws_storage::{
  check_writable, cloud_folders, data_dir, estimate_extras, prepare_cloud_destination, BackupSettings, BackupState, CloudFolder, CloudService,
  Extras, Health, Interval,
};

/// The choices of retention that the steppers move through.
const COUNTS: [(&str, &str, usize, usize); 3] = [
  ("Keep the newest", "How many of the latest backups are kept.", 1, 50),
  ("Then one a week for", "Weeks that keep their newest backup after those.", 0, 52),
  ("Then one a month for", "Months that keep their newest backup after those.", 0, 60),
];

/// The setting behind the retention count at `position` of [`COUNTS`].
fn count_of(settings: &mut BackupSettings, position: usize) -> &mut usize {
  match position {
    0 => &mut settings.keep_newest,
    1 => &mut settings.keep_weekly,
    _ => &mut settings.keep_monthly,
  }
}

/// Whether the destination can be written to.
enum Access {
  /// No destination, or not looked at yet.
  Unknown,
  Checking,
  Granted,
  Denied(SharedString),
}

/// The name and the button id of a cloud service.
fn service_names(service: CloudService) -> (&'static str, &'static str) {
  match service {
    CloudService::ICloud => ("iCloud Drive", "backup-use-icloud"),
    CloudService::GoogleDrive => ("Google Drive", "backup-use-google-drive"),
    CloudService::Dropbox => ("Dropbox", "backup-use-dropbox"),
    CloudService::OneDrive => ("OneDrive", "backup-use-onedrive"),
  }
}

/// The page: the settings, the state of the last backup and the sizes of the optional sections.
pub(crate) struct BackupPage {
  /// The fields of the retention counts, in the order of [`COUNTS`], and what listens to them.
  counts: [Entity<InputState>; 3],
  _counts_changes: Vec<Subscription>,
  settings: BackupSettings,
  state: BackupState,
  service: Option<Entity<BackupService>>,
  /// The size of what each optional section would add: saved versions, drafts and terminal layouts; `None` until measured.
  sizes: Option<[u64; 3]>,
  /// Whether a password for scheduled backups is kept in the credential store; `None` until looked up (the lookup is slow).
  password_kept: Option<bool>,
  /// The password typed to be kept for scheduled backups.
  password: Entity<InputState>,
  /// What the last attempt to keep a password said.
  password_note: Option<SharedString>,
  /// The measuring and the credential lookup, kept on the page so closing it stops them.
  jobs: Vec<Task<()>>,
  _service_events: Option<Subscription>,
  /// The sections that are open, by their id; all are closed at first.
  open: std::collections::HashSet<&'static str>,
  /// The copy of the newest backup in Cloudflare R2.
  r2: Entity<crate::backup_r2::R2Section>,
  /// The cloud folders found on this computer.
  clouds: Vec<CloudFolder>,
  access: Access,
  _r2_changes: Subscription,
}

impl BackupPage {
  /// Loads the settings and the state, and measures the optional sections in the background.
  pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
    let service = BackupService::global(cx);
    let events = service.as_ref().map(|service| {
      cx.subscribe(service, |this, _, event: &BackupEvent, cx| {
        if matches!(event, BackupEvent::Changed | BackupEvent::Finished(_)) {
          this.reload(cx);
        }
      })
    });
    let password = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(tr("backupPasswordSealed")));
    let r2 = cx.new(|cx| crate::backup_r2::R2Section::new(window, cx));
    // The checklist at the top follows the connection.
    let _r2_changes = cx.observe(&r2, |_, _, cx| cx.notify());
    let mut settings = BackupSettings::load(&data_dir());
    let counts: [Entity<InputState>; 3] = std::array::from_fn(|position| {
      let value = count_of(&mut settings, position).to_string();
      cx.new(|cx| InputState::new(window, cx).default_value(value))
    });
    let _counts_changes = counts.iter().enumerate().flat_map(|(position, field)| Self::watch_count(position, field, window, cx)).collect();
    let mut page = Self {
      settings,
      counts,
      _counts_changes,
      state: BackupState::load(&data_dir()),
      service,
      sizes: None,
      password_kept: None,
      password,
      password_note: None,
      jobs: Vec::new(),
      _service_events: events,
      open: Default::default(),
      r2,
      clouds: Vec::new(),
      access: Access::Unknown,
      _r2_changes,
    };
    page.find_clouds(cx);
    page.check_access(cx);
    page.measure(cx);
    page.look_up_password(cx);
    page
  }

  /// Reads the state again after a backup ran.
  fn reload(&mut self, cx: &mut Context<Self>) {
    self.state = BackupState::load(&data_dir());
    self.measure(cx);
    cx.notify();
  }

  /// Saves the settings after a change and redraws.
  fn changed(&mut self, cx: &mut Context<Self>) {
    if let Err(error) = self.settings.save(&data_dir()) {
      crate::failures::save_failed(tr("backupBackupSettings"), error, cx);
    }
    cx.notify();
  }

  /// Measures the optional sections without blocking the interface.
  fn measure(&mut self, cx: &mut Context<Self>) {
    let job = cx.background_spawn(async move {
      let all = Extras { history: true, recovery: true, terminals: true };
      let mut totals = [0u64; 3];
      for (name, bytes) in estimate_extras(&data_dir(), &[], all) {
        let slot = if name.starts_with("history") {
          0
        } else if name.starts_with("recovery") {
          1
        } else {
          2
        };
        totals[slot] += bytes;
      }
      totals
    });
    self.jobs.push(cx.spawn(async move |this, cx| {
      let totals = job.await;
      let _ = this.update(cx, |this, cx| {
        this.sizes = Some(totals);
        cx.notify();
      });
    }));
  }

  /// Asks the credential store whether a password is kept; this starts a program on some systems, so it never runs on the interface thread.
  fn look_up_password(&mut self, cx: &mut Context<Self>) {
    let job = cx.background_spawn(async move { schedule_password(&schedule_store()).is_some() });
    self.jobs.push(cx.spawn(async move |this, cx| {
      let kept = job.await;
      let _ = this.update(cx, |this, cx| {
        this.password_kept = Some(kept);
        cx.notify();
      });
    }));
  }

  /// Keeps the typed password for scheduled backups (a weak one is refused with the advice) or forgets the kept one.
  fn keep_password(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
    let typed = self.password.read(cx).value().to_string();
    let job = cx.background_spawn(async move {
      let store = schedule_store();
      if keep {
        remember_schedule_password(&store, &typed).map(|assessment| trf("backupKeptSystems", &[&assessment.hint]))
      } else {
        forget_schedule_password(&store);
        Ok(tr("backupForgottenScheduled").to_owned())
      }
    });
    self.password.update(cx, |field, cx| field.set_value("", window, cx));
    self.jobs.push(cx.spawn(async move |this, cx| {
      let outcome = job.await;
      let _ = this.update(cx, |this, cx| {
        match outcome {
          Ok(note) => {
            this.password_kept = Some(keep);
            this.password_note = Some(note.into());
          }
          Err(message) => this.password_note = Some(message.into()),
        }
        cx.notify();
      });
    }));
  }

  /// A short sentence for when the next automatic backup runs.
  fn next_run(&self) -> String {
    if self.settings.destination.is_none() {
      return tr("backupChooseDestination").to_owned();
    }
    let mut ways = Vec::new();
    if let Some(interval) = self.settings.interval {
      let when = self
        .state
        .last_backup
        .map_or(tr("backupPageSoon").to_owned(), |last| ws_storage::file_stamp(last + interval.seconds()).replace('-', " ").to_owned());
      ways.push(trf("backupPageWhen", &[&(if interval == Interval::Daily { tr("commonDaily") } else { tr("commonWeeklyLower") }), &when]));
    }
    if self.settings.on_quit {
      ways.push(tr("backupWhenAppQuits").to_owned());
    }
    if self.settings.after_changes {
      ways.push(tr("backupPageAfterChanges").to_owned());
    }
    if ways.is_empty() {
      tr("backupNeverOwn").to_owned()
    } else {
      ways.join(", ")
    }
  }

  /// What the last backup holds.
  fn contents(&self) -> String {
    let mut parts = vec![tr("backupSettingsProjects").to_owned()];
    parts.push(if self.state.secrets_password_set { tr("backupSealedSecrets").to_owned() } else { tr("backupPageNoSecrets").to_owned() });
    for (on, name) in [
      (self.settings.include_history, tr("backupSavedVersions")),
      (self.settings.include_recovery, tr("backupPageEditorDrafts")),
      (self.settings.include_terminals, tr("backupTerminalLayouts")),
    ] {
      if on {
        parts.push(name.to_owned());
      }
    }
    parts.join(", ")
  }

  /// A switch that changes one flag of the settings.
  fn flag(&self, id: &'static str, label: &'static str, value: bool, change: fn(&mut BackupSettings, bool), cx: &mut Context<Self>) -> Switch {
    Switch::new(id).accessibility_label(label).checked(value).on_click(cx.listener(move |this, checked: &bool, _, cx| {
      change(&mut this.settings, *checked);
      this.changed(cx);
    }))
  }

  /// Takes a retention count, from the buttons or from typing, and saves it when it changed.
  fn keep_count(&mut self, position: usize, value: usize, cx: &mut Context<Self>) {
    let (_, _, low, high) = COUNTS[position];
    let count = count_of(&mut self.settings, position);
    if (low..=high).contains(&value) && *count != value {
      *count = value;
      self.changed(cx);
    }
  }

  /// Listens to the field of one retention count: its buttons, what is typed, and leaving it, which shows the kept value again.
  fn watch_count(position: usize, field: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) -> [Subscription; 2] {
    let steps = cx.subscribe_in(field, window, move |this, field, event: &NumberInputEvent, window, cx| {
      let NumberInputEvent::Step(action) = event;
      let (_, _, low, high) = COUNTS[position];
      let current = *count_of(&mut this.settings, position);
      let next = match action {
        StepAction::Increment => current.saturating_add(1).min(high),
        StepAction::Decrement => current.saturating_sub(1).max(low),
      };
      this.keep_count(position, next, cx);
      field.update(cx, |field, cx| field.set_value(next.to_string(), window, cx));
    });
    let typed = cx.subscribe_in(field, window, move |this, field, event: &InputEvent, window, cx| match event {
      InputEvent::Change => {
        if let Ok(value) = field.read(cx).value().trim().parse() {
          this.keep_count(position, value, cx);
        }
      }
      InputEvent::Blur => {
        let kept = count_of(&mut this.settings, position).to_string();
        field.update(cx, |field, cx| field.set_value(kept, window, cx));
      }
      _ => {}
    });
    [steps, typed]
  }

  /// The line that opens and closes a section, with a few words on what it holds.
  fn section(&self, id: &'static str, title: &'static str, summary: String, cx: &mut Context<Self>) -> impl IntoElement {
    let icon = match id {
      "backup-options" => "icons/settings-2.svg",
      _ => "icons/list-checks.svg",
    };
    let muted = cx.theme().muted_foreground;
    let chevron = if self.open.contains(id) { "icons/chevron-down.svg" } else { "icons/chevron-right.svg" };
    h_flex()
      .id(id)
      .test_support()
      .w_full()
      .px_4()
      .py_3()
      .gap_3()
      .items_center()
      .cursor_pointer()
      .child(tile(icon, cx))
      .child(Label::new(title).flex_none().font_weight(FontWeight::SEMIBOLD))
      .child(div().flex_1().min_w_0().truncate().text_right().text_size(FONT_SIZE_SM).text_color(muted).child(summary))
      .child(Icon::empty().path(chevron).size_4().flex_none().text_color(muted))
      .on_click(cx.listener(move |this, _, _, cx| {
        if !this.open.remove(id) {
          this.open.insert(id);
        }
        cx.notify();
      }))
  }

  /// Looks for the folders of cloud services.
  fn find_clouds(&mut self, cx: &mut Context<Self>) {
    let job = cx.background_spawn(async move { std::env::home_dir().map(|home| cloud_folders(&home)).unwrap_or_default() });
    self.jobs.push(cx.spawn(async move |this, cx| {
      let clouds = job.await;
      let _ = this.update(cx, |this, cx| {
        this.clouds = clouds;
        cx.notify();
      });
    }));
  }

  /// Tries writing to the chosen folder, which also has the system ask for the permission it needs.
  fn check_access(&mut self, cx: &mut Context<Self>) {
    let Some(folder) = self.settings.destination.clone() else {
      self.access = Access::Unknown;
      cx.notify();
      return;
    };
    // A folder that is not there is left alone: an unplugged disk must not be replaced by a new folder.
    self.settle(cx.background_spawn(async move { check_writable(&folder).map(|()| folder) }), cx);
  }

  /// Makes the folder for backups in a cloud folder and takes it as the destination.
  fn use_cloud(&mut self, cloud: CloudFolder, cx: &mut Context<Self>) {
    self.settle(cx.background_spawn(async move { prepare_cloud_destination(&cloud) }), cx);
  }

  /// Shows the check while `work` runs; the folder it returns becomes the destination.
  fn settle(&mut self, work: Task<std::io::Result<PathBuf>>, cx: &mut Context<Self>) {
    self.access = Access::Checking;
    cx.notify();
    self.jobs.push(cx.spawn(async move |this, cx| {
      let outcome = work.await;
      let _ = this.update(cx, |this, cx| {
        match outcome {
          Ok(folder) => {
            this.access = Access::Granted;
            if this.settings.destination.as_ref() != Some(&folder) {
              this.settings.destination = Some(folder);
              this.changed(cx);
            }
          }
          Err(error) => this.access = Access::Denied(error.to_string().into()),
        }
        cx.notify();
      });
    }));
  }

  /// Opens the folder picker and keeps the chosen folder as the destination.
  fn choose_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let picked =
      cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(tr("backupPageChoose").into()) });
    self.jobs.push(cx.spawn_in(window, async move |this, cx| {
      let Ok(Ok(Some(paths))) = picked.await else { return };
      let Some(path) = paths.into_iter().next() else { return };
      let _ = this.update(cx, |this, cx| {
        this.settings.destination = Some(path);
        this.changed(cx);
        this.check_access(cx);
      });
    }));
  }

  /// The places a backup can go: each cloud folder found, any other folder, and how the access check of the chosen one went.
  fn places(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let destination = self.settings.destination.as_deref();
    let checking = matches!(self.access, Access::Checking);
    let mut rows: Vec<Div> = self
      .clouds
      .iter()
      .map(|cloud| {
        let (name, id) = service_names(cloud.service);
        let control = if destination.is_some_and(|folder| folder.starts_with(&cloud.path)) {
          badge(tr("agentAccountsInUse"), cx).into_any_element()
        } else {
          let cloud = cloud.clone();
          Button::new(id)
            .small()
            .outline()
            .label(tr("backupUseThis"))
            .disabled(checking)
            .on_click(cx.listener(move |this, _, _, cx| this.use_cloud(cloud.clone(), cx)))
            .into_any_element()
        };
        row("icons/cloud.svg", name, tr("backupCloudKept"), control, cx)
      })
      .collect();
    let other = h_flex()
      .gap_2()
      .child(
        Button::new("backup-choose")
          .small()
          .outline()
          .label(tr("backupChooseEllipsis"))
          .on_click(cx.listener(|this, _, window, cx| this.choose_destination(window, cx))),
      )
      .child(Button::new("backup-clear").small().ghost().label(tr("commonClear")).disabled(destination.is_none()).on_click(cx.listener(
        |this, _, _, cx| {
          this.settings.destination = None;
          this.access = Access::Unknown;
          this.changed(cx);
        },
      )));
    let chosen = destination.map_or(tr("backupNoFolderChosen").to_owned(), display_path);
    rows.push(row("icons/folder.svg", tr("backupOtherFolder"), chosen, other, cx));
    let theme = cx.theme();
    let line =
      |mark: AnyElement, text: SharedString| h_flex().gap_3().px_4().py_3().items_center().child(mark).child(div().flex_1().min_w_0().child(text));
    let icon = |path: &'static str, color: Hsla| Icon::empty().path(path).size_4().text_color(color).into_any_element();
    match &self.access {
      Access::Unknown => {}
      Access::Checking => rows.push(line(Spinner::new().small().into_any_element(), tr("backupCheckingPermission").into())),
      Access::Granted => rows.push(line(icon("icons/circle-check.svg", theme.success), tr("backupPermissionGranted").into())),
      Access::Denied(reason) => {
        let mut denied = line(icon("icons/circle-x.svg", theme.danger), trf("backupPermissionDenied", &[reason]).into());
        if cfg!(target_os = "macos") {
          denied = denied.child(
            Button::new("backup-system-settings")
              .small()
              .outline()
              .label(tr("systemOpenSettings"))
              .on_click(|_, _, cx| cx.open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_FilesAndFolders")),
          );
        }
        rows.push(
          denied.child(
            Button::new("backup-check-again")
              .small()
              .ghost()
              .label(tr("commonCheckAgain"))
              .on_click(cx.listener(|this, _, _, cx| this.check_access(cx))),
          ),
        );
      }
    }
    card(&palette, rows)
  }

  /// What is set up, so that what is missing is seen at once.
  fn checklist(&self, cx: &App) -> Div {
    let theme = cx.theme();
    let items = [
      ("commonFolder", self.settings.destination.is_some() && !matches!(self.access, Access::Denied(_))),
      ("backupReadySchedule", self.settings.interval.is_some() || self.settings.on_quit || self.settings.after_changes),
      ("backupReadyBackup", self.state.last_backup.is_some()),
      ("backupReadyCloud", self.r2.read(cx).healthy()),
      // Secrets are only sealed into automatic backups when they are switched on and a password is kept for them.
      ("commonSecrets", self.settings.include_secrets && self.password_kept == Some(true)),
    ];
    h_flex().flex_wrap().gap_4().children(items.map(|(title, done)| {
      let (path, color) = if done { ("icons/circle-check.svg", theme.success) } else { ("icons/circle-dot.svg", theme.muted_foreground) };
      h_flex()
        .gap_1p5()
        .items_center()
        .child(Icon::empty().path(path).size_4().text_color(color))
        .child(Label::new(tr(title)).text_size(FONT_SIZE_SM))
    }))
  }
}

impl Render for BackupPage {
  /// Draws the status, the actions and the options as cards of rows, like the other pages of Settings.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let busy = self.service.as_ref().is_some_and(|service| service.read(cx).running());
    let health = self.service.as_ref().map(|service| service.read(cx).health().clone());
    let last = self.state.last_backup.map_or(tr("commonNever").to_owned(), |time| ws_storage::file_stamp(time).replace('-', " "));
    let place = self.state.last_destination.as_deref().map(|path| display_path(std::path::Path::new(path))).unwrap_or_else(|| "—".into());
    let warning = match health {
      Some(Health::Failed(reason)) => Some(trf("backupLastBackupFailed", &[&reason])),
      Some(Health::Missing) => Some(tr("backupStoreSecrets").to_owned()),
      Some(Health::Stale(days)) => Some(trf("commonLastBackupDays", &[&days])),
      _ => None,
    };
    let headline = if self.state.last_backup.is_some() { trf("backupLastBackupLast", &[&last]) } else { tr("backupNotBackedUpYet").to_owned() };
    let facts = self.state.last_size.map(|size| format!("{} · {place}", size_label(size)));
    let link =
      |id: &'static str, label: &'static str, icon: &'static str| Button::new(id).small().outline().label(label).icon(Icon::empty().path(icon));
    let (mark, tint) = match &warning {
      Some(_) => ("icons/shield-alert.svg", cx.theme().danger),
      None if self.state.last_backup.is_some() => ("icons/shield-check.svg", cx.theme().success),
      None => ("icons/database-backup.svg", muted),
    };
    let hero = v_flex()
      .px_4()
      .py_4()
      .gap_3()
      .child(
        h_flex()
          .gap_3()
          .items_start()
          .child(icon_tile(mark, Some(tint), &palette))
          .child(
            v_flex()
              .flex_1()
              .min_w_0()
              .gap_1()
              .child(Label::new(headline).font_weight(FontWeight::SEMIBOLD))
              .children(facts.map(|facts| div().truncate().text_size(FONT_SIZE_SM).text_color(muted).child(facts)))
              .child(div().text_size(FONT_SIZE_SM).text_color(muted).child(trf("backupPageContains", &[&self.contents()])))
              .children(warning.map(|text| div().text_size(FONT_SIZE_SM).text_color(cx.theme().danger).child(text))),
          )
          .child(
            Button::new("backup-now").primary().label(if busy { tr("commonBackingUp") } else { tr("commonBackUpNow") }).disabled(busy).on_click(
              |_, window, cx| {
                window.dispatch_action(Box::new(crate::BackUpNow), cx);
              },
            ),
          ),
      )
      .child(self.checklist(cx))
      .child(
        h_flex()
          .gap_2()
          .child(
            link("backup-restore", tr("backupPageRestore"), "icons/rotate-ccw.svg")
              .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::RestoreFromBackup), cx)),
          )
          .child(
            link("backup-verify", tr("backupPageVerify"), "icons/circle-check.svg")
              .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::VerifyBackup), cx)),
          )
          .child(link("backup-open", tr("backupPageOpenFolder"), "icons/folder-open.svg").disabled(self.settings.destination.is_none()).on_click(
            cx.listener(|this, _, _, cx| {
              if let Some(destination) = &this.settings.destination {
                cx.reveal_path(destination);
              }
            }),
          )),
      );
    let choices = [None, Some(Interval::Daily), Some(Interval::Weekly)];
    let chosen = choices.iter().position(|choice| *choice == self.settings.interval).unwrap_or(0);
    let page = cx.entity();
    let pick = Rc::new(move |position: usize, cx: &mut App| {
      page.update(cx, |this, cx| {
        this.settings.interval = choices[position];
        this.changed(cx);
      })
    });
    let labels = vec![tr("commonOff").into(), tr("backupPageDaily").into(), tr("commonWeekly").into()];
    let interval = choice_menu("backup-interval", labels, chosen, pick);
    let schedule = vec![
      row("icons/calendar-clock.svg", tr("backupPageSchedule"), self.next_run(), interval, cx),
      row(
        "icons/power.svg",
        tr("backupWhenAppQuits2"),
        tr("backupMakeBackupApp"),
        self.flag("backup-quit", tr("backupWhenAppQuits2"), self.settings.on_quit, |s, v| s.on_quit = v, cx),
        cx,
      ),
      row(
        "icons/file-pen-line.svg",
        tr("backupAfterChanges2"),
        tr("backupFewMinutesAfter"),
        self.flag("backup-changes", tr("backupAfterChanges2"), self.settings.after_changes, |s, v| s.after_changes = v, cx),
        cx,
      ),
    ];
    let mut options = vec![row(
      "icons/battery-medium.svg",
      tr("backupNotWhileSaving"),
      tr("backupScheduledBackups"),
      self.flag("backup-power", tr("backupNotWhileSaving"), self.settings.skip_on_battery_saver, |s, v| s.skip_on_battery_saver = v, cx),
      cx,
    )];
    let retention: Vec<Div> = ["backup-newest", "backup-weekly-count", "backup-monthly-count"]
      .into_iter()
      .zip(COUNTS)
      .zip(&self.counts)
      .map(|((id, (title, help, ..)), field)| {
        let control = div().id(id).test_support().w_32().flex_none().child(NumberInput::new(field).small().accessibility_label(tr(title)));
        row("icons/layers.svg", tr(title), tr(help), control, cx)
      })
      .collect();
    options.extend(retention);
    options.push(row(
      "icons/bell.svg",
      tr("backupPageRemindMe"),
      trf("backupQuietNoticeOnce", &[&self.settings.stale_days]),
      self.flag("backup-remind", tr("backupPageRemindMe"), self.settings.remind, |s, v| s.remind = v, cx),
      cx,
    ));
    let size_of = |slot: usize| self.sizes.map_or("measuring…".to_owned(), |sizes| trf("backupPageAbout", &[&(size_label(sizes[slot]))]));
    // Secrets have a section of their own that is always open: they are off by default, and hidden in a closed section the person
    // would only learn that a backup has no keys after reading the file.
    let mut secrets = vec![row(
      "icons/lock-keyhole.svg",
      tr("commonSecrets"),
      tr("backupScheduledBackupsSeal"),
      self.flag("backup-secrets", tr("commonSecrets"), self.settings.include_secrets, |s, v| s.include_secrets = v, cx),
      cx,
    )];
    if self.settings.include_secrets {
      let kept = self.password_kept.unwrap_or(false);
      secrets.push(
        v_flex()
          .gap_2()
          .px_4()
          .py_3()
          .child(
            h_flex()
              .gap_2()
              .items_center()
              .child(div().w_64().child(crate::components::soft_input(&self.password, cx).mask_toggle()))
              .child(
                Button::new("backup-keep-password")
                  .small()
                  .outline()
                  .label(tr("backupPageKeepPassword"))
                  .on_click(cx.listener(|this, _, window, cx| this.keep_password(true, window, cx))),
              )
              .child(
                Button::new("backup-forget-password")
                  .small()
                  .ghost()
                  .label(tr("commonForget"))
                  .disabled(!kept)
                  .on_click(cx.listener(|this, _, window, cx| this.keep_password(false, window, cx))),
              ),
          )
          .child(
            Label::new(self.password_note.clone().unwrap_or_else(|| match self.password_kept {
              Some(true) => tr("backupPasswordKeptFailed").into(),
              Some(false) => tr("backupNoPasswordKept").into(),
              None => tr("backupLookingPassword").into(),
            }))
            .text_size(FONT_SIZE_SM)
            .text_color(muted),
          ),
      );
    }
    let content = vec![
      row(
        "icons/history.svg",
        tr("backupSavedVersions2"),
        trf("backupEarlierVersions", &[&size_of(0)]),
        self.flag("backup-history", tr("backupSavedVersions2"), self.settings.include_history, |s, v| s.include_history = v, cx),
        cx,
      ),
      row(
        "icons/file-text.svg",
        tr("backupEditorDrafts2"),
        trf("backupUnsavedTextOpen", &[&size_of(1)]),
        self.flag("backup-recovery", tr("backupEditorDrafts2"), self.settings.include_recovery, |s, v| s.include_recovery = v, cx),
        cx,
      ),
      row(
        "icons/square-terminal.svg",
        tr("backupTerminalLayouts2"),
        trf("backupSavedTabsSplits", &[&size_of(2)]),
        self.flag("backup-terminals", tr("backupTerminalLayouts2"), self.settings.include_terminals, |s, v| s.include_terminals = v, cx),
        cx,
      ),
    ];
    // Each section shows only its own line until it is opened.
    let included =
      1 + [self.settings.include_history, self.settings.include_recovery, self.settings.include_terminals].into_iter().filter(|on| *on).count();
    let extras = trf("backupSettingsProjectsPlus", &[&(included - 1)]);
    let kept = trf("backupPageKeepsNewest", &[&self.settings.keep_newest]);
    let mut advanced = vec![div().child(self.section("backup-options", tr("backupPageOptions"), kept, cx))];
    if self.open.contains("backup-options") {
      advanced.extend(options);
    }
    let mut holds = vec![div().child(self.section("backup-included", tr("backupIncluded"), extras, cx))];
    if self.open.contains("backup-included") {
      holds.extend(content);
    }
    v_flex()
      .gap_6()
      .child(card(&palette, vec![div().child(hero)]))
      .child(section(tr("backupWhereTitle"), self.places(cx)))
      .child(section(tr("backupCloudTitle"), self.r2.clone()))
      .child(section(tr("commonSecrets"), card(&palette, secrets)))
      .child(section(tr("backupWhenTitle"), card(&palette, schedule)))
      .child(v_flex().gap_3().child(card(&palette, advanced)).child(card(&palette, holds)))
  }
}
