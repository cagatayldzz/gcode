//! The Backup page of Settings: what the last backup was and where it went, the buttons to back up, restore and verify, and the options of
//! automatic backups. Every choice is written to `backup_settings.json` as soon as it is made.

use crate::{
  backup_service::{BackupEvent, BackupService},
  components::{display_path, size_label},
  settings_window::{card, plain_row, row},
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::base::Selectable as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::InputState,
    label::Label,
    switch::Switch,
    v_flex, ActiveTheme as _, Disableable as _, Sizable as _,
  },
  *,
};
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
    let password = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("Password for the sealed secrets"));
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
      eprintln!("Could not save the backup settings: {error}");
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
        remember_schedule_password(&store, &typed)
          .map(|assessment| format!("Kept in the system's credential store. {} It cannot be reset.", assessment.hint))
      } else {
        forget_schedule_password(&store);
        Ok("Forgotten. Scheduled backups leave the secrets out.".to_owned())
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
      return "Choose a destination first".to_owned();
    }
    let mut ways = Vec::new();
    if let Some(interval) = self.settings.interval {
      let when =
        self.state.last_backup.map_or("soon".to_owned(), |last| ws_storage::file_stamp(last + interval.seconds()).replace('-', " ").to_owned());
      ways.push(format!("{} ({when})", if interval == Interval::Daily { "daily" } else { "weekly" }));
    }
    if self.settings.on_quit {
      ways.push("when the app quits".to_owned());
    }
    if self.settings.after_changes {
      ways.push("after changes".to_owned());
    }
    if ways.is_empty() {
      "Never on its own".to_owned()
    } else {
      ways.join(", ")
    }
  }

  /// What the last backup holds.
  fn contents(&self) -> String {
    let mut parts = vec!["settings, projects, accounts and trust".to_owned()];
    parts.push(if self.state.secrets_password_set { "sealed secrets".to_owned() } else { "no secrets".to_owned() });
    for (on, name) in [
      (self.settings.include_history, "saved versions"),
      (self.settings.include_recovery, "editor drafts"),
      (self.settings.include_terminals, "terminal layouts"),
    ] {
      if on {
        parts.push(name.to_owned());
      }
    }
    parts.join(", ")
  }

  /// A switch that changes one flag of the settings.
  fn flag(&self, id: &'static str, value: bool, change: fn(&mut BackupSettings, bool), cx: &mut Context<Self>) -> Switch {
    Switch::new(id).checked(value).on_click(cx.listener(move |this, checked: &bool, _, cx| {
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

  /// Opens the folder picker and keeps the chosen folder as the destination.
  fn choose_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Choose".into()) });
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
    let last = self.state.last_backup.map_or("Never".to_owned(), |time| ws_storage::file_stamp(time).replace('-', " "));
    let place = self.state.last_destination.as_deref().map(|path| display_path(std::path::Path::new(path))).unwrap_or_else(|| "—".into());
    let mut status = vec![
      plain_row("Last backup", Label::new(last), &palette),
      plain_row("Size", Label::new(self.state.last_size.map_or("—".to_owned(), size_label)), &palette),
      plain_row("Location", Label::new(place).max_w_96().overflow_hidden().whitespace_nowrap().text_ellipsis(), &palette),
      plain_row("Next run", Label::new(self.next_run()), &palette),
      plain_row("Contains", Label::new(self.contents()).max_w_96(), &palette),
    ];
    let warning = match health {
      Some(Health::Failed(reason)) => Some(format!("The last backup failed: {reason}")),
      Some(Health::Missing) => Some("You store secrets and have never made a backup.".to_owned()),
      Some(Health::Stale(days)) => Some(format!("The last backup is {days} day(s) old.")),
      _ => None,
    };
    if let Some(text) = warning {
      status.push(h_flex().px_4().py_3().child(Label::new(text).text_color(cx.theme().danger)));
    }
    let actions = h_flex()
      .gap_2()
      .px_4()
      .py_3()
      .child(Button::new("backup-now").primary().small().label(if busy { "Backing up…" } else { "Back up now" }).disabled(busy).on_click(
        |_, window, cx| {
          window.dispatch_action(Box::new(crate::BackUpNow), cx);
        },
      ))
      .child(Button::new("backup-restore").small().outline().label("Restore…").on_click(|_, window, cx| {
        window.dispatch_action(Box::new(crate::RestoreFromBackup), cx);
      }))
      .child(Button::new("backup-verify").small().outline().label("Verify…").on_click(|_, window, cx| {
        window.dispatch_action(Box::new(crate::VerifyBackup), cx);
      }))
      .child(Button::new("backup-open").small().outline().label("Open destination").disabled(self.settings.destination.is_none()).on_click(
        cx.listener(|this, _, _, cx| {
          if let Some(destination) = &this.settings.destination {
            cx.reveal_path(destination);
          }
        }),
      ));
    let destination = self.settings.destination.as_deref().map_or("No folder chosen".to_owned(), display_path);
    let interval = self.settings.interval;
    let pick = |id: &'static str, label: &'static str, value: Option<Interval>, cx: &mut Context<Self>| {
      Button::new(id).small().label(label).selected(interval == value).outline().on_click(cx.listener(move |this, _, _, cx| {
        this.settings.interval = value;
        this.changed(cx);
      }))
    };
    let mut schedule = vec![
      row(
        "Destination",
        format!("{destination}. A folder you already sync (iCloud Drive, Dropbox, a NAS or an external disk) works. If it is not there, the backup waits and the status says why."),
        h_flex()
          .gap_2()
          .child(Button::new("backup-choose").small().outline().label("Choose…").on_click(cx.listener(|this, _, window, cx| this.choose_destination(window, cx))))
          .child(Button::new("backup-clear").small().ghost().label("Clear").disabled(self.settings.destination.is_none()).on_click(cx.listener(|this, _, _, cx| {
            this.settings.destination = None;
            this.changed(cx);
          }))),
        &palette,
      ),
      row(
        "Schedule",
        "How often a backup is made without being asked.",
        h_flex().gap_1().child(pick("backup-off", "Off", None, cx)).child(pick("backup-daily", "Daily", Some(Interval::Daily), cx)).child(pick("backup-weekly", "Weekly", Some(Interval::Weekly), cx)),
        &palette,
      ),
      row("When the app quits", "Make a backup as the app closes, if anything changed.", self.flag("backup-quit", self.settings.on_quit, |s, v| s.on_quit = v, cx), &palette),
      row(
        "After changes",
        "A few minutes after settings, projects or secrets change.",
        self.flag("backup-changes", self.settings.after_changes, |s, v| s.after_changes = v, cx),
        &palette,
      ),
      row(
        "Not while saving power",
        "Scheduled backups wait while the system is in Low Power Mode (macOS). Back up now does not wait.",
        self.flag("backup-power", self.settings.skip_on_battery_saver, |s, v| s.skip_on_battery_saver = v, cx),
        &palette,
      ),
    ];
    let steppers = [
      ("backup-newest", self.settings.keep_newest, COUNTS[0], (|s: &mut BackupSettings, v| s.keep_newest = v) as fn(&mut BackupSettings, usize)),
      ("backup-weekly-count", self.settings.keep_weekly, COUNTS[1], |s, v| s.keep_weekly = v),
      ("backup-monthly-count", self.settings.keep_monthly, COUNTS[2], |s, v| s.keep_monthly = v),
    ];
    let retention: Vec<Div> = steppers
      .into_iter()
      .map(|(id, value, (title, help, low, high), set)| row(title, help, self.stepper(id, value, (low, high), set, cx), &palette))
      .collect();
    schedule.extend(retention);
    let size_of = |slot: usize| self.sizes.map_or("measuring…".to_owned(), |sizes| format!("about {}", size_label(sizes[slot])));
    let mut content = vec![
      row(
        "Secrets",
        "Scheduled backups seal the secrets under a password kept in the system's credential store. Without one they are left out, and the backup says so.",
        self.flag("backup-secrets", self.settings.include_secrets, |s, v| s.include_secrets = v, cx),
        &palette,
      ),
    ];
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
                  .label("Keep password")
                  .on_click(cx.listener(|this, _, window, cx| this.keep_password(true, window, cx))),
              )
              .child(
                Button::new("backup-forget-password")
                  .small()
                  .ghost()
                  .label("Forget")
                  .disabled(!kept)
                  .on_click(cx.listener(|this, _, window, cx| this.keep_password(false, window, cx))),
              ),
          )
          .child(
            Label::new(self.password_note.clone().unwrap_or_else(|| match self.password_kept {
              Some(true) => "A password is kept. It cannot be reset: without it the sealed secrets cannot be opened.".into(),
              Some(false) => "No password is kept, so scheduled backups leave the secrets out.".into(),
              None => "Looking for the password…".into(),
            }))
            .text_size(FONT_SIZE_SM)
            .text_color(muted),
          ),
      );
    }
    content.extend([
      row(
        "Saved versions",
        format!("The earlier versions of edited files ({}). Off keeps the backup small.", size_of(0)),
        self.flag("backup-history", self.settings.include_history, |s, v| s.include_history = v, cx),
        &palette,
      ),
      row(
        "Editor drafts",
        format!("Unsaved text of open files ({}).", size_of(1)),
        self.flag("backup-recovery", self.settings.include_recovery, |s, v| s.include_recovery = v, cx),
        &palette,
      ),
      row(
        "Terminal layouts",
        format!("The saved tabs and splits of each project ({}).", size_of(2)),
        self.flag("backup-terminals", self.settings.include_terminals, |s, v| s.include_terminals = v, cx),
        &palette,
      ),
    ]);
    let reminders = vec![row(
      "Remind me",
      format!("A quiet notice, once every {} days at most, when there is no backup or it is old.", self.settings.stale_days),
      self.flag("backup-remind", self.settings.remind, |s, v| s.remind = v, cx),
      &palette,
    )];
    v_flex()
      .gap_6()
      .child(card(&palette, status))
      .child(card(&palette, vec![div().child(actions)]))
      .child(v_flex().gap_2().child(Label::new("Automatic backups").font_weight(FontWeight::SEMIBOLD)).child(card(&palette, schedule)))
      .child(v_flex().gap_2().child(Label::new("What is included").font_weight(FontWeight::SEMIBOLD)).child(card(&palette, content)))
      .child(self.r2.clone())
      .child(card(&palette, reminders))
  }
}
