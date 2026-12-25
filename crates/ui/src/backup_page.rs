//! The Backup page of Settings: what the last backup was and where it went, the buttons to back up, restore and verify, and the options of
//! automatic backups. Every choice is written to `backup_settings.json` as soon as it is made.

use crate::settings_window::look::{tile, Tint};
use crate::strings::{tr, trf};
use crate::{
  backup_service::{BackupEvent, BackupService},
  components::{display_path, size_label},
  components::{icon_tile, segmented, Segment},
  settings_window::{card, row},
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::InputState,
    label::Label,
    switch::Switch,
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _,
  },
  *,
};
use std::rc::Rc;
use ws_hosting::secrets_backup::{forget_schedule_password, remember_schedule_password, schedule_password, schedule_store};
use ws_storage::{data_dir, estimate_extras, BackupSettings, BackupState, Extras, Health, Interval};

/// The choices of retention that the steppers move through.
const COUNTS: [(&str, &str, usize, usize); 3] = [
  ("Keep the newest", "How many of the latest backups are kept.", 1, 50),
  ("Then one a week for", "Weeks that keep their newest backup after those.", 0, 52),
  ("Then one a month for", "Months that keep their newest backup after those.", 0, 60),
];

/// The page: the settings, the state of the last backup and the sizes of the optional sections.
pub(crate) struct BackupPage {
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
    let mut page = Self {
      settings: BackupSettings::load(&data_dir()),
      state: BackupState::load(&data_dir()),
      service,
      sizes: None,
      password_kept: None,
      password,
      password_note: None,
      jobs: Vec::new(),
      _service_events: events,
      open: Default::default(),
      r2: cx.new(|cx| crate::backup_r2::R2Section::new(window, cx)),
    };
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

  /// A stepper that moves one of the retention counts.
  fn stepper(
    &self,
    id: &'static str,
    value: usize,
    (low, high): (usize, usize),
    set: fn(&mut BackupSettings, usize),
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    h_flex()
      .gap_2()
      .items_center()
      .child(Button::new(SharedString::from(format!("{id}-less"))).small().outline().label("−").disabled(value <= low).on_click(cx.listener(
        move |this, _, _, cx| {
          set(&mut this.settings, value.saturating_sub(1).max(low));
          this.changed(cx);
        },
      )))
      .child(Label::new(value.to_string()).w_8())
      .child(Button::new(SharedString::from(format!("{id}-more"))).small().outline().label("+").disabled(value >= high).on_click(cx.listener(
        move |this, _, _, cx| {
          set(&mut this.settings, (value + 1).min(high));
          this.changed(cx);
        },
      )))
  }

  /// The line that opens and closes a section, with a few words on what it holds.
  fn section(&self, id: &'static str, title: &'static str, summary: String, cx: &mut Context<Self>) -> impl IntoElement {
    let (icon, tint) = match id {
      "backup-options" => ("icons/settings-2.svg", Tint::Blue),
      "backup-included" => ("icons/list-checks.svg", Tint::Green),
      _ => ("icons/cloud.svg", Tint::Orange),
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
      .child(tile(icon, tint, cx))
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
      });
    }));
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
    let destination = self.settings.destination.as_deref().map_or(tr("backupNoFolderChosen").to_owned(), display_path);
    let choices = [None, Some(Interval::Daily), Some(Interval::Weekly)];
    let chosen = choices.iter().position(|choice| *choice == self.settings.interval).unwrap_or(0);
    let page = cx.entity();
    let pick = Rc::new(move |position: usize, cx: &mut App| {
      page.update(cx, |this, cx| {
        this.settings.interval = choices[position];
        this.changed(cx);
      })
    });
    let interval = segmented(
      "backup-interval",
      vec![
        Segment { label: tr("commonOff"), icon: "icons/circle-off.svg" },
        Segment { label: tr("backupPageDaily"), icon: "icons/calendar-clock.svg" },
        Segment { label: tr("commonWeekly"), icon: "icons/calendar-days.svg" },
      ],
      chosen,
      pick,
      cx,
    );
    let schedule = vec![
      row(
        ("icons/folder.svg", Tint::Blue),
        tr("backupPageDestination"),
        destination,
        h_flex()
          .gap_2()
          .child(
            Button::new("backup-choose")
              .small()
              .outline()
              .label(tr("backupChooseEllipsis"))
              .on_click(cx.listener(|this, _, window, cx| this.choose_destination(window, cx))),
          )
          .child(Button::new("backup-clear").small().ghost().label(tr("commonClear")).disabled(self.settings.destination.is_none()).on_click(
            cx.listener(|this, _, _, cx| {
              this.settings.destination = None;
              this.changed(cx);
            }),
          )),
        cx,
      ),
      row(("icons/calendar-clock.svg", Tint::Purple), tr("backupPageSchedule"), self.next_run(), interval, cx),
    ];
    let mut options = vec![
      row(
        ("icons/power.svg", Tint::Orange),
        tr("backupWhenAppQuits2"),
        tr("backupMakeBackupApp"),
        self.flag("backup-quit", tr("backupWhenAppQuits2"), self.settings.on_quit, |s, v| s.on_quit = v, cx),
        cx,
      ),
      row(
        ("icons/file-pen-line.svg", Tint::Blue),
        tr("backupAfterChanges2"),
        tr("backupFewMinutesAfter"),
        self.flag("backup-changes", tr("backupAfterChanges2"), self.settings.after_changes, |s, v| s.after_changes = v, cx),
        cx,
      ),
      row(
        ("icons/battery-medium.svg", Tint::Yellow),
        tr("backupNotWhileSaving"),
        tr("backupScheduledBackups"),
        self.flag("backup-power", tr("backupNotWhileSaving"), self.settings.skip_on_battery_saver, |s, v| s.skip_on_battery_saver = v, cx),
        cx,
      ),
    ];
    let steppers = [
      ("backup-newest", self.settings.keep_newest, COUNTS[0], (|s: &mut BackupSettings, v| s.keep_newest = v) as fn(&mut BackupSettings, usize)),
      ("backup-weekly-count", self.settings.keep_weekly, COUNTS[1], |s, v| s.keep_weekly = v),
      ("backup-monthly-count", self.settings.keep_monthly, COUNTS[2], |s, v| s.keep_monthly = v),
    ];
    let retention: Vec<Div> = steppers
      .into_iter()
      .map(|(id, value, (title, help, low, high), set)| {
        let control = self.stepper(id, value, (low, high), set, cx);
        row(("icons/layers.svg", Tint::Gray), tr(title), tr(help), control, cx)
      })
      .collect();
    options.extend(retention);
    options.push(row(
      ("icons/bell.svg", Tint::Red),
      tr("backupPageRemindMe"),
      trf("backupQuietNoticeOnce", &[&self.settings.stale_days]),
      self.flag("backup-remind", tr("backupPageRemindMe"), self.settings.remind, |s, v| s.remind = v, cx),
      cx,
    ));
    let size_of = |slot: usize| self.sizes.map_or("measuring…".to_owned(), |sizes| trf("backupPageAbout", &[&(size_label(sizes[slot]))]));
    let mut content = vec![row(
      ("icons/lock-keyhole.svg", Tint::Orange),
      tr("commonSecrets"),
      tr("backupScheduledBackupsSeal"),
      self.flag("backup-secrets", tr("commonSecrets"), self.settings.include_secrets, |s, v| s.include_secrets = v, cx),
      cx,
    )];
    if self.settings.include_secrets {
      let kept = self.password_kept.unwrap_or(false);
      content.push(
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
    content.extend([
      row(
        ("icons/history.svg", Tint::Purple),
        tr("backupSavedVersions2"),
        trf("backupEarlierVersions", &[&size_of(0)]),
        self.flag("backup-history", tr("backupSavedVersions2"), self.settings.include_history, |s, v| s.include_history = v, cx),
        cx,
      ),
      row(
        ("icons/file-text.svg", Tint::Cyan),
        tr("backupEditorDrafts2"),
        trf("backupUnsavedTextOpen", &[&size_of(1)]),
        self.flag("backup-recovery", tr("backupEditorDrafts2"), self.settings.include_recovery, |s, v| s.include_recovery = v, cx),
        cx,
      ),
      row(
        ("icons/square-terminal.svg", Tint::Green),
        tr("backupTerminalLayouts2"),
        trf("backupSavedTabsSplits", &[&size_of(2)]),
        self.flag("backup-terminals", tr("backupTerminalLayouts2"), self.settings.include_terminals, |s, v| s.include_terminals = v, cx),
        cx,
      ),
    ]);
    // Each section shows only its own line until it is opened.
    let included =
      1 + [self.settings.include_history, self.settings.include_recovery, self.settings.include_terminals].into_iter().filter(|on| *on).count();
    let extras = trf("backupSettingsProjectsPlus", &[&(included - 1 + usize::from(self.settings.include_secrets))]);
    let kept = trf("backupPageKeepsNewest", &[&self.settings.keep_newest]);
    let mut advanced = vec![div().child(self.section("backup-options", tr("backupPageOptions"), kept, cx))];
    if self.open.contains("backup-options") {
      advanced.extend(options);
    }
    let mut holds = vec![div().child(self.section("backup-included", tr("backupIncluded"), extras, cx))];
    if self.open.contains("backup-included") {
      holds.extend(content);
    }
    let cloud = self.r2.read(cx).status();
    let cloud = card(&palette, vec![div().child(self.section("backup-cloud", tr("backupPageCloudflareR2"), cloud, cx))]);
    v_flex()
      .gap_3()
      .child(card(&palette, vec![div().child(hero)]))
      .child(card(&palette, schedule))
      .child(card(&palette, advanced))
      .child(card(&palette, holds))
      .child(cloud)
      .children(self.open.contains("backup-cloud").then(|| self.r2.clone()))
  }
}
