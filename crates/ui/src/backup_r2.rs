//! The Cloudflare R2 part of the Backup page. Connecting is two buttons: one opens the page that makes a token with the permissions
//! filled in, the other takes the token from the clipboard and checks, one line at a time, that the copy of the newest backup will
//! work. The keys can still be typed by hand. The secret access key goes to the credential store and the token is kept nowhere.

use crate::settings_window::look::badge;
use crate::strings::{tr, trf};
use crate::{
  backup_service::{BackupEvent, BackupService, UploadProgress},
  components::soft_input,
  labels::{size_label, time_ago},
  settings_window::{card, plain_row, row},
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    attachment::{Attachment, AttachmentContent, AttachmentDescription, AttachmentMedia, AttachmentStatus, AttachmentTitle},
    button::{Button, ButtonVariants as _},
    h_flex,
    input::InputState,
    label::Label,
    spinner::Spinner,
    stepper::{Stepper, StepperItem},
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
  },
  prelude::FluentBuilder as _,
  *,
};
use ws_hosting::{
  cloudflare::{looks_like_token, r2_secret, token_page, CloudAccount, Cloudflare, API},
  r2::{probe, R2Config, SECRET_KEY},
  secrets_backup::schedule_store,
  TokenStore as _,
};
use ws_storage::{data_dir, BackupState};

/// What connecting checks, in order.
const CHECKS: [&str; 4] = ["backupCheckToken", "backupCheckAccount", "backupR2Bucket", "backupCheckAccess"];

/// Where one check stands.
#[derive(Clone)]
enum Check {
  Waiting,
  Running,
  /// Passed, with what was found.
  Passed(SharedString),
  /// Failed, with why.
  Failed(SharedString),
}

/// A token that reaches several accounts, held until one is chosen.
struct Pending {
  token: String,
  token_id: String,
  accounts: Vec<CloudAccount>,
}

/// The connection to R2 and the state of the copy.
pub(crate) struct R2Section {
  config: Option<R2Config>,
  account: Entity<InputState>,
  bucket: Entity<InputState>,
  key_id: Entity<InputState>,
  secret: Entity<InputState>,
  /// The checks of the connection being made or last tried; `None` before the first try.
  checks: Option<[Check; CHECKS.len()]>,
  /// The accounts to choose from.
  pending: Option<Pending>,
  /// Whether the page that makes a token was opened, which moves the steps on to connecting.
  opened: bool,
  /// Whether the fields for typing the keys are shown.
  by_hand: bool,
  /// What the last Save or Remove said.
  note: Option<SharedString>,
  /// The credential store is slow, so it is written off the interface thread.
  job: Option<Task<()>>,
  _service_events: Option<Subscription>,
  /// Redraws the page while the service reports the progress of an upload.
  _service_changes: Option<Subscription>,
}

impl R2Section {
  /// Fills the form with the saved choice; the secret is never read back into it.
  pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
    let config = R2Config::load(&data_dir());
    // Every key starts hidden, so that a shared screen shows none of them; the eye in each field reveals it.
    let mut field = |value: Option<&String>, placeholder: &'static str, cx: &mut Context<Self>| {
      let value = value.cloned().unwrap_or_default();
      cx.new(|cx| {
        let mut state = InputState::new(window, cx).masked(true).placeholder(placeholder);
        state.set_value(value, window, cx);
        state
      })
    };
    let account = field(config.as_ref().map(|config| &config.account_id), tr("backupR2AccountId"), cx);
    let bucket = field(config.as_ref().map(|config| &config.bucket), tr("backupR2Bucket"), cx);
    let key_id = field(config.as_ref().map(|config| &config.access_key_id), tr("backupR2AccessKeyId"), cx);
    let secret = field(None, tr("backupR2SecretAccess"), cx);
    // An upload changes what the status line says.
    let events = BackupService::global(cx).map(|service| {
      cx.subscribe(&service, |this, _, event: &BackupEvent, cx| {
        if matches!(event, BackupEvent::Uploaded(_) | BackupEvent::Changed) {
          this.config = R2Config::load(&data_dir());
          cx.notify();
        }
      })
    });
    let changes = BackupService::global(cx).map(|service| cx.observe(&service, |_, _, cx| cx.notify()));
    Self {
      config,
      account,
      bucket,
      key_id,
      secret,
      checks: None,
      pending: None,
      opened: false,
      by_hand: false,
      note: None,
      job: None,
      _service_events: events,
      _service_changes: changes,
    }
  }

  /// Checks the typed values, keeps the secret in the credential store and writes the choice.
  fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let typed = |input: &Entity<InputState>, cx: &App| input.read(cx).value().trim().to_string();
    // The whole S3 address from the dashboard works too: the account is its first part.
    let account = typed(&self.account, cx);
    let account = account.trim_start_matches("https://").split(".r2.cloudflarestorage.com").next().unwrap_or_default().to_owned();
    let config = R2Config { account_id: account, bucket: typed(&self.bucket, cx), access_key_id: typed(&self.key_id, cx), ..R2Config::default() };
    let secret = typed(&self.secret, cx);
    let refused = config.check().err().or_else(|| (secret.is_empty() && self.config.is_none()).then(|| tr("backupR2EnterSecret").into()));
    if let Some(reason) = refused {
      self.note = Some(reason.into());
      cx.notify();
      return;
    }
    self.secret.update(cx, |input, cx| input.set_value("", window, cx));
    let stored = cx.background_spawn(async move {
      if !secret.is_empty() {
        schedule_store().set(SECRET_KEY, &secret)?;
      }
      config.save(&data_dir()).map_err(|error| error.to_string())?;
      Ok::<_, String>(config)
    });
    self.job = Some(cx.spawn(async move |this, cx| {
      let result = stored.await;
      let _ = this.update(cx, |this, cx| {
        match result {
          Ok(config) => (this.config, this.note) = (Some(config), Some(tr("backupR2SavedUploadNow").into())),
          Err(reason) => this.note = Some(reason.into()),
        }
        cx.notify();
      });
    }));
  }

  /// Forgets the choice and the secret. The copy in the bucket stays.
  fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    for input in [&self.account, &self.bucket, &self.key_id, &self.secret] {
      input.update(cx, |input, cx| input.set_value("", window, cx));
    }
    self.config = None;
    // Connecting again starts from the first step.
    self.opened = false;
    self.note = Some(tr("backupR2RemovedCopy").into());
    let work = cx.background_spawn(async {
      schedule_store().delete(SECRET_KEY);
      R2Config::remove(&data_dir())
    });
    self.job = Some(cx.spawn(async move |_, cx| {
      if let Err(error) = work.await {
        cx.update(|cx| crate::failures::report(trf("backupR2RemoveR2Failed", &[&error]), cx));
      }
    }));
    cx.notify();
  }

  /// What the last upload did.
  fn last_upload(&self) -> String {
    match &self.config {
      None => tr("backupR2NotSetUp").into(),
      Some(R2Config { error: Some(error), .. }) => trf("backupR2FailedError", &[error]),
      // The person's own clock, then how long ago that was, so the age needs no arithmetic.
      Some(R2Config { uploaded_at: Some(time), .. }) => {
        let ago = time_ago(std::time::UNIX_EPOCH + std::time::Duration::from_secs(*time));
        format!("{} · {ago}", crate::backup_page::local_stamp(*time))
      }
      Some(_) => tr("commonNever").into(),
    }
  }

  /// Whether a copy is set up and its last upload did not fail.
  pub(crate) fn healthy(&self) -> bool {
    self.config.as_ref().is_some_and(|config| config.error.is_none())
  }

  /// Takes the token from the clipboard and starts checking it. Anything that does not look like a token is not sent anywhere.
  fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let token = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default().trim().to_string();
    if !looks_like_token(&token) {
      self.note = Some(tr("backupR2NoToken").into());
      cx.notify();
      return;
    }
    (self.note, self.pending) = (None, None);
    self.checks = Some(std::array::from_fn(|_| Check::Waiting));
    self.job = Some(cx.spawn_in(window, async move |this, cx| {
      let value = token.clone();
      let verify = move || Cloudflare { base: API, token: &value }.verify().map(|id| (id, tr("backupCheckTokenValid").to_string()));
      let Some(token_id) = check(&this, cx, 0, verify).await else { return };
      let value = token.clone();
      let list = move || {
        let accounts = Cloudflare { base: API, token: &value }.accounts()?;
        let found = match accounts.as_slice() {
          [only] => only.name.clone(),
          _ => tr("backupChooseAccount").to_string(),
        };
        Ok((accounts, found))
      };
      let Some(accounts) = check(&this, cx, 1, list).await else { return };
      let _ = this.update_in(cx, |this, window, cx| match accounts.as_slice() {
        [only] => this.finish_connecting(token, token_id, only.clone(), window, cx),
        _ => {
          this.pending = Some(Pending { token, token_id, accounts });
          cx.notify();
        }
      });
    }));
  }

  /// Makes the bucket in `account`, proves that the keys open it and keeps them.
  fn finish_connecting(&mut self, token: String, token_id: String, account: CloudAccount, window: &mut Window, cx: &mut Context<Self>) {
    self.pending = None;
    if let Some(checks) = &mut self.checks {
      checks[1] = Check::Passed(account.name.clone().into());
    }
    self.job = Some(cx.spawn_in(window, async move |this, cx| {
      let bucket = format!("{}-backups", ws_product::slug());
      let (value, id, name) = (token.clone(), account.id.clone(), bucket.clone());
      let make = move || {
        let made = Cloudflare { base: API, token: &value }.ensure_bucket(&id, &name)?;
        Ok(((), trf(if made { "backupBucketMade" } else { "backupBucketFound" }, &[&name])))
      };
      if check(&this, cx, 2, make).await.is_none() {
        return;
      }
      let config = R2Config { account_id: account.id, bucket, access_key_id: token_id, ..R2Config::default() };
      let secret = r2_secret(&token);
      // The keys are only kept once they are known to open the bucket.
      let keep = move || {
        probe(&config, &secret, &config.endpoint(), now())?;
        schedule_store().set(SECRET_KEY, &secret)?;
        config.save(&data_dir()).map_err(|error| error.to_string())?;
        Ok((config, tr("backupAccessGranted").to_string()))
      };
      let Some(config) = check(&this, cx, 3, keep).await else { return };
      let _ = this.update_in(cx, |this, window, cx| {
        // The token is not needed any more, so it does not stay on the clipboard.
        if cx.read_from_clipboard().and_then(|item| item.text()).is_some_and(|text| text.trim() == token) {
          cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
        }
        for (input, value) in [(&this.account, &config.account_id), (&this.bucket, &config.bucket), (&this.key_id, &config.access_key_id)] {
          input.update(cx, |input, cx| input.set_value(value.clone(), window, cx));
        }
        this.config = Some(config);
        this.note = Some(tr("backupR2Connected").into());
        // The newest backup goes up at once; without one there is nothing to send yet.
        if BackupState::load(&data_dir()).last_destination.is_some() {
          upload_now(cx);
        }
        cx.notify();
      });
    }));
  }

  /// One line of the checks: its mark, what is checked and what came of it.
  fn check_row(&self, title: &'static str, check: &Check, cx: &App) -> Div {
    let theme = cx.theme();
    let icon = |path: &'static str, color: Hsla| Icon::empty().path(path).size_4().text_color(color).into_any_element();
    let (mark, detail, color) = match check {
      Check::Waiting => (icon("icons/circle-dot.svg", theme.muted_foreground), None, theme.muted_foreground),
      Check::Running => (Spinner::new().small().into_any_element(), Some(tr("commonChecking").into()), theme.muted_foreground),
      Check::Passed(found) => (icon("icons/circle-check.svg", theme.success), Some(found.clone()), theme.muted_foreground),
      Check::Failed(reason) => (icon("icons/circle-x.svg", theme.danger), Some(reason.clone()), theme.danger),
    };
    h_flex().gap_3().px_4().py_2().items_start().child(div().flex_none().pt_0p5().child(mark)).child(
      v_flex()
        .flex_1()
        .min_w_0()
        .child(Label::new(tr(title)))
        .children(detail.map(|text: SharedString| div().text_size(FONT_SIZE_SM).text_color(color).child(text))),
    )
  }
}

/// What one step of connecting says, with its button below.
fn step_body(title: &'static str, hint: &'static str, action: Button, cx: &App) -> Div {
  // The Kit sizes a step to its content, so the width is bounded here for the hint to wrap.
  v_flex()
    .max_w_96()
    .gap_1()
    .items_start()
    .child(Label::new(title).font_weight(FontWeight::MEDIUM))
    .child(Label::new(hint).text_size(FONT_SIZE_SM).text_color(colors(cx).text_secondary))
    .child(action)
}

/// The row of an upload: the copy as an attachment, with what is happening, how much has gone and the bar.
fn upload_row(upload: UploadProgress, cx: &App) -> Div {
  let UploadProgress { sent, total, done } = upload;
  // The last twentieth belongs to R2's answer, so the bar is only full once the copy is confirmed.
  let percent = sent as f32 / total.max(1) as f32 * 95.;
  // Only the sending can be measured; preparing and waiting for the answer show a spinner.
  let (status, words) = if done {
    (AttachmentStatus::Complete, tr("backupR2UploadDone"))
  } else if total == 0 {
    (AttachmentStatus::Processing, tr("backupR2UploadPreparing"))
  } else if sent < total {
    (AttachmentStatus::Uploading, tr("backupR2Uploading"))
  } else {
    (AttachmentStatus::Processing, tr("backupR2UploadConfirming"))
  };
  let icon = match done {
    true => Icon::new(IconName::CircleCheck).text_color(cx.theme().success),
    false => Icon::empty().path("icons/cloud-upload.svg"),
  };
  // The Kit puts the percentage behind the amount while the copy is being sent.
  let amount = (total > 0).then(|| format!("{} / {}", size_label(sent.min(total)), size_label(total)));
  let content = AttachmentContent::new()
    .title(AttachmentTitle::new(words))
    .when_some(amount, |content, amount| content.description(AttachmentDescription::new(amount)));
  let card =
    Attachment::new().id("r2-upload-card").w_full().status(status).progress(percent).media(AttachmentMedia::new().child(icon)).content(content);
  div().px_4().py_3().child(card)
}

/// Runs one check in the background and shows how it went; returns what it found when it passed.
async fn check<T: Send + 'static>(
  this: &WeakEntity<R2Section>,
  cx: &mut AsyncWindowContext,
  index: usize,
  work: impl FnOnce() -> Result<(T, String), String> + Send + 'static,
) -> Option<T> {
  let show = |cx: &mut AsyncWindowContext, state: Check| {
    this.update(cx, |this, cx| {
      if let Some(checks) = &mut this.checks {
        checks[index] = state;
      }
      cx.notify();
    })
  };
  // A closed page ends the connecting here.
  show(cx, Check::Running).ok()?;
  match cx.background_spawn(async move { work() }).await {
    Ok((found, detail)) => {
      show(cx, Check::Passed(detail.into())).ok()?;
      Some(found)
    }
    Err(reason) => {
      let _ = show(cx, Check::Failed(reason.into()));
      None
    }
  }
}

/// The time in seconds since 1970, which signs a request.
fn now() -> u64 {
  std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

/// Sends the newest backup to the bucket.
fn upload_now(cx: &mut App) {
  if let Some(service) = BackupService::global(cx) {
    service.update(cx, |service, cx| service.upload_now(cx));
  }
}

impl Render for R2Section {
  /// Connect or the connection, the checks of the last try, then the keys for those who type them.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let set_up = self.config.is_some();
    let connecting = self.checks.as_ref().is_some_and(|checks| checks.iter().any(|check| matches!(check, Check::Running)));
    let mut rows = Vec::new();
    let service = BackupService::global(cx);
    let upload = service.as_ref().and_then(|service| service.read(cx).upload_progress());
    // A backup or an upload that runs makes the button wait, since the service would ignore it.
    let busy = service.as_ref().is_some_and(|service| service.read(cx).running());
    match &self.config {
      Some(config) => {
        let description = trf("backupR2CopyGoes", &[&config.bucket]);
        rows.push(row("icons/cloud.svg", tr("backupPageCloudflareR2"), description, badge(tr("connectorsConnected"), cx), cx));
        rows.push(plain_row("icons/cloud-upload.svg", tr("backupR2LastUpload"), Label::new(self.last_upload()).max_w_96(), cx));
        rows.extend(upload.map(|upload| upload_row(upload, cx)));
        // Built from the saved choice, so it follows whichever account and bucket are connected.
        let page = config.dashboard_url();
        rows.push(
          h_flex()
            .gap_2()
            .px_4()
            .py_3()
            .child(
              Button::new("r2-upload")
                .small()
                .primary()
                .label(tr("backupR2UploadNow"))
                .loading(upload.is_some_and(|upload| !upload.done))
                .disabled(busy)
                .on_click(|_, _, cx| upload_now(cx)),
            )
            .child(
              Button::new("r2-restore")
                .small()
                .outline()
                .label(tr("backupR2RestoreFromR2"))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::RestoreFromR2), cx)),
            )
            .child(
              Button::new("r2-open-bucket")
                .small()
                .outline()
                .icon(Icon::empty().path("icons/external-link.svg"))
                .label(tr("backupR2OpenBucket"))
                .on_click(move |_, _, cx| cx.open_url(&page)),
            )
            .child(Button::new("r2-remove").small().ghost().label(tr("connectionsDisconnect")).on_click(cx.listener(|this, _, window, cx| {
              this.checks = None;
              this.remove(window, cx);
            }))),
        );
      }
      None => {
        let open = Button::new("r2-open-cloudflare")
          .small()
          .outline()
          .icon(Icon::empty().path("icons/external-link.svg"))
          .label(tr("backupOpenCloudflare"))
          .on_click(cx.listener(|this, _, _, cx| {
            cx.open_url(&token_page(&format!("{} backups", ws_product::NAME)));
            this.opened = true;
            cx.notify();
          }));
        let paste = Button::new("r2-connect")
          .small()
          .primary()
          .icon(Icon::empty().path("icons/plug.svg"))
          .label(tr("backupPasteConnect"))
          .disabled(connecting)
          .on_click(cx.listener(|this, _, window, cx| this.connect(window, cx)));
        // A token from an earlier visit can be pasted at once, so a try to connect also reaches the second step.
        let current = usize::from(self.opened || self.checks.is_some());
        let steps = Stepper::new("r2-steps").vertical().selected_index(current).items([
          // The space below the first step is where the line to the second one is drawn.
          StepperItem::new().pb_4().child(step_body(tr("backupStepToken"), tr("backupStepTokenHint"), open, cx)),
          StepperItem::new().child(step_body(tr("connectAccountConnect"), tr("backupStepPasteHint"), paste, cx)),
        ]);
        rows.push(div().px_4().py_3().child(steps));
      }
    }
    if let Some(checks) = &self.checks {
      rows.extend(CHECKS.iter().zip(checks).map(|(title, check)| self.check_row(title, check, cx)));
    }
    if let Some(pending) = &self.pending {
      let choices = pending.accounts.iter().map(|account| {
        let chosen = account.clone();
        Button::new(SharedString::from(format!("r2-account-{}", account.id))).small().outline().label(account.name.clone()).on_click(cx.listener(
          move |this, _, window, cx| {
            if let Some(Pending { token, token_id, .. }) = this.pending.take() {
              this.finish_connecting(token, token_id, chosen.clone(), window, cx);
            }
          },
        ))
      });
      rows.push(h_flex().flex_wrap().gap_2().px_4().py_3().children(choices));
    }
    if let Some(note) = self.note.clone() {
      rows.push(div().px_4().py_3().child(Label::new(note).text_size(FONT_SIZE_SM).text_color(muted)));
    }
    rows.push(
      div().px_4().py_2().child(
        Button::new("r2-manual")
          .small()
          .ghost()
          .icon(Icon::empty().path(if self.by_hand { "icons/chevron-down.svg" } else { "icons/chevron-right.svg" }))
          .label(tr("backupKeysByHand"))
          .on_click(cx.listener(|this, _, _, cx| {
            this.by_hand = !this.by_hand;
            cx.notify();
          })),
      ),
    );
    if self.by_hand {
      let field = |input: &Entity<InputState>, cx: &App| div().w_80().child(soft_input(input, cx).mask_toggle());
      rows.extend([
        row("icons/id-card.svg", tr("backupR2AccountId"), tr("backupR2ShownR2"), field(&self.account, cx), cx),
        row("icons/database.svg", tr("backupR2Bucket"), tr("backupR2PrivateBucket"), field(&self.bucket, cx), cx),
        row("icons/key-round.svg", tr("backupR2AccessKeyId"), tr("backupR2R2ApiToken"), field(&self.key_id, cx), cx),
        row("icons/lock-keyhole.svg", tr("backupR2SecretAccess"), tr("backupR2KeptSystems"), field(&self.secret, cx), cx),
        h_flex().gap_2().px_4().py_3().child(
          Button::new("r2-save")
            .small()
            .outline()
            .label(tr("commonSave"))
            .disabled(set_up && connecting)
            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
        ),
      ]);
    }
    card(&palette, rows)
  }
}
