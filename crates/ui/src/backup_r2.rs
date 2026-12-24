//! The Cloudflare R2 part of the Backup page: where the copy of the newest backup goes, and the buttons to upload and restore it. The
//! secret access key is typed here and goes straight to the credential store.

use crate::strings::{tr, trf};
use crate::{
  backup_service::{BackupEvent, BackupService},
  components::soft_input,
  settings_window::{card, plain_row, row},
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::InputState,
    label::Label,
    ActiveTheme as _, Disableable as _, Sizable as _,
  },
  *,
};
use ws_hosting::{
  r2::{R2Config, SECRET_KEY},
  secrets_backup::schedule_store,
  TokenStore as _,
};
use ws_storage::data_dir;

/// The form and the state of the copy in R2.
pub(crate) struct R2Section {
  config: Option<R2Config>,
  account: Entity<InputState>,
  bucket: Entity<InputState>,
  key_id: Entity<InputState>,
  secret: Entity<InputState>,
  /// What the last Save or Remove said.
  note: Option<SharedString>,
  /// The credential store is slow, so it is written off the interface thread.
  job: Option<Task<()>>,
  _service_events: Option<Subscription>,
}

impl R2Section {
  /// Fills the form with the saved choice; the secret is never read back into it.
  pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
    let config = R2Config::load(&data_dir());
    let mut field = |value: Option<&String>, placeholder: &'static str, masked: bool, cx: &mut Context<Self>| {
      let value = value.cloned().unwrap_or_default();
      cx.new(|cx| {
        let mut state = InputState::new(window, cx).masked(masked).placeholder(placeholder);
        state.set_value(value, window, cx);
        state
      })
    };
    let account = field(config.as_ref().map(|config| &config.account_id), tr("Account ID"), false, cx);
    let bucket = field(config.as_ref().map(|config| &config.bucket), tr("Bucket"), false, cx);
    let key_id = field(config.as_ref().map(|config| &config.access_key_id), tr("Access key ID"), false, cx);
    let secret = field(None, tr("Secret access key"), true, cx);
    // An upload changes what the status line says.
    let events = BackupService::global(cx).map(|service| {
      cx.subscribe(&service, |this, _, event: &BackupEvent, cx| {
        if matches!(event, BackupEvent::Uploaded(_) | BackupEvent::Changed) {
          this.config = R2Config::load(&data_dir());
          cx.notify();
        }
      })
    });
    Self { config, account, bucket, key_id, secret, note: None, job: None, _service_events: events }
  }

  /// Checks the typed values, keeps the secret in the credential store and writes the choice.
  fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let typed = |input: &Entity<InputState>, cx: &App| input.read(cx).value().trim().to_string();
    // The whole S3 address from the dashboard works too: the account is its first part.
    let account = typed(&self.account, cx);
    let account = account.trim_start_matches("https://").split(".r2.cloudflarestorage.com").next().unwrap_or_default().to_owned();
    let config = R2Config { account_id: account, bucket: typed(&self.bucket, cx), access_key_id: typed(&self.key_id, cx), ..R2Config::default() };
    let secret = typed(&self.secret, cx);
    let refused = config.check().err().or_else(|| (secret.is_empty() && self.config.is_none()).then(|| tr("Enter the secret access key.").into()));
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
          Ok(config) => (this.config, this.note) = (Some(config), Some(tr("Saved. Upload now to try it.").into())),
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
    self.note = Some(tr("Removed. The copy in the bucket stays.").into());
    let work = cx.background_spawn(async {
      schedule_store().delete(SECRET_KEY);
      R2Config::remove(&data_dir())
    });
    self.job = Some(cx.spawn(async move |_, cx| {
      if let Err(error) = work.await {
        cx.update(|cx| crate::failures::report(trf("Could not remove the R2 settings: {error}", &[&error]), cx));
      }
    }));
    cx.notify();
  }

  /// What the last upload did.
  pub(crate) fn status(&self) -> String {
    match &self.config {
      None => tr("Not set up").into(),
      Some(R2Config { error: Some(error), .. }) => trf("Failed: {error}", &[&error]),
      Some(R2Config { uploaded_at: Some(time), .. }) => ws_storage::file_stamp(*time).replace('-', " "),
      Some(_) => tr("Never").into(),
    }
  }
}

impl Render for R2Section {
  /// The fields as rows, then the status and the buttons.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let set_up = self.config.is_some();
    let field = |input: &Entity<InputState>, cx: &App| div().w_80().child(soft_input(input, cx));
    let buttons = h_flex()
      .gap_2()
      .px_4()
      .py_3()
      .child(Button::new("r2-save").small().primary().label(tr("Save")).on_click(cx.listener(|this, _, window, cx| this.save(window, cx))))
      .child(Button::new("r2-upload").small().outline().label(tr("Upload now")).disabled(!set_up).on_click(|_, _, cx| {
        if let Some(service) = BackupService::global(cx) {
          service.update(cx, |service, cx| service.upload_now(cx));
        }
      }))
      .child(
        Button::new("r2-restore")
          .small()
          .outline()
          .label(tr("Restore from R2…"))
          .disabled(!set_up)
          .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::RestoreFromR2), cx)),
      )
      .child(
        Button::new("r2-remove")
          .small()
          .ghost()
          .label(tr("Remove"))
          .disabled(!set_up)
          .on_click(cx.listener(|this, _, window, cx| this.remove(window, cx))),
      );
    let mut rows = vec![
      row(tr("Account ID"), tr("Shown on the R2 overview page of the Cloudflare dashboard."), field(&self.account, cx), &palette),
      row(tr("Bucket"), tr("A private bucket you made for this. It holds one file, which each upload replaces."), field(&self.bucket, cx), &palette),
      row(tr("Access key ID"), tr("From an R2 API token with Object Read & Write for this bucket only."), field(&self.key_id, cx), &palette),
      row(
        tr("Secret access key"),
        tr("Kept in the system's credential store. Leave empty to keep the saved one."),
        field(&self.secret, cx),
        &palette,
      ),
      plain_row(tr("Last upload"), Label::new(self.status()).max_w_96(), &palette),
      div().child(buttons),
    ];
    if let Some(note) = self.note.clone() {
      rows.push(div().px_4().py_3().child(Label::new(note).text_size(FONT_SIZE_SM).text_color(cx.theme().muted_foreground)));
    }
    card(&palette, rows)
  }
}
