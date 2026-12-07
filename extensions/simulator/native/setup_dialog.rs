//! Presents Android SDK setup as a modal with explicit download and license choices.

use crate::script_view::ScriptView;
use futures::{channel::mpsc, StreamExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    progress::Progress,
    scroll::ScrollableElement as _,
    v_flex, ActiveTheme as _, WindowExt as _,
  },
  *,
};
use std::sync::{
  atomic::{AtomicBool, Ordering},
  Arc,
};
use ws_terminal::{Palette, Session, SessionEvent, SessionOptions};

/// The setup state retained while the modal is open.
pub(crate) struct AndroidSetupDialog {
  view: WeakEntity<ScriptView>,
  session: Option<Session>,
  output: SharedString,
  review_file: Option<tempfile::NamedTempFile>,
  licenses: Option<SharedString>,
  details: bool,
  failed: bool,
  finished: bool,
  _events: Option<Task<()>>,
}

impl AndroidSetupDialog {
  /// Keep a weak reference so an installer cannot keep a removed extension alive.
  pub(crate) fn new(view: WeakEntity<ScriptView>) -> Self {
    Self { view, session: None, output: "".into(), review_file: None, licenses: None, details: false, failed: false, finished: false, _events: None }
  }

  /// Start the fixed installer only after the user confirms the download.
  fn start(&mut self, cx: &mut Context<Self>) {
    let script = super::android::setup_path();
    // Give this run a private transcript so long agreements survive PTY scrollback limits.
    let (review_file, args) = match tempfile::NamedTempFile::new().and_then(|file| {
      let script = script.to_str().ok_or_else(|| std::io::Error::other("Invalid installer path"))?;
      let review = file.path().to_str().ok_or_else(|| std::io::Error::other("Invalid license transcript path"))?;
      let args = vec![script.into(), "--confirmed".into(), review.into()];
      Ok((file, args))
    }) {
      Ok(run) => run,
      Err(error) => {
        self.output = format!("Could not prepare Android setup: {error}").into();
        self.failed = true;
        self.finished = true;
        cx.notify();
        return;
      }
    };
    let (sender, mut receiver) = mpsc::unbounded();
    let pending = Arc::new(AtomicBool::new(false));
    let queued = pending.clone();
    let options =
      SessionOptions { program: Some(("/bin/bash".into(), args)), working_directory: script.parent().map(ToOwned::to_owned), ..Default::default() };
    // Use a PTY for the SDK tool's interactive prompts. Coalesce output during download bursts.
    match Session::spawn(options, 120, 256, move |event| {
      if event != SessionEvent::Wakeup || !queued.swap(true, Ordering::AcqRel) {
        let _ = sender.unbounded_send(event);
      }
    }) {
      Ok(session) => {
        self.session = Some(session);
        self.review_file = Some(review_file);
        self._events = Some(cx.spawn(async move |this, cx| {
          while let Some(event) = receiver.next().await {
            pending.store(false, Ordering::Release);
            if this.update(cx, |this, cx| this.update_output(event, cx)).is_err() {
              break;
            }
          }
        }));
      }
      Err(error) => {
        self.output = format!("Could not start Android setup: {error}").into();
        self.failed = true;
        self.finished = true;
      }
    }
    cx.notify();
  }

  /// Capture recent output and expose only a visible yes/no prompt as an interactive decision.
  fn update_output(&mut self, event: SessionEvent, cx: &mut Context<Self>) {
    if !matches!(event, SessionEvent::Wakeup | SessionEvent::Exit(_)) {
      return;
    }
    if let Some(session) = &self.session {
      let snapshot = session.snapshot(&Palette::dark());
      let lines: Vec<_> = (0..snapshot.lines.len()).map(|index| snapshot.line_text(index)).collect();
      let output = lines.join("\n");
      let output = output.trim();
      if self.output.as_ref() != output {
        self.output = output.to_owned().into();
        // Read the complete transcript only when the installer is waiting for the single approval.
        if output.ends_with("Accept all displayed Android SDK licenses? [y/N]") {
          if let Some(file) = &self.review_file {
            match std::fs::read_to_string(file.path()) {
              Ok(text) => self.licenses = Some(text.into()),
              Err(error) => {
                self.output = format!("Could not read the Android SDK licenses: {error}").into();
                self.details = true;
              }
            }
          }
        }
      }
    }
    if let SessionEvent::Exit(code) = event {
      self.session = None;
      self.licenses = None;
      self.review_file = None;
      self.details = code != Some(0);
      self.failed = code != Some(0);
      self.finished = true;
      if let Some(view) = self.view.upgrade() {
        view.update(cx, |view, cx| view.send_event(serde_json::json!({"kind": "click", "id": "refresh"}), cx));
      }
    }
    cx.notify();
  }

  /// Approve the reviewed license set once, then resume the installer.
  fn accept_licenses(&mut self, cx: &mut Context<Self>) {
    if let Some(session) = &self.session {
      if self.licenses.take().is_some() {
        session.write(&b"y\r"[..]);
        cx.notify();
      }
    }
  }

  /// End the installer process group before closing a running setup dialog.
  fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(session) = &self.session {
      if let Err(error) = session.terminate() {
        window.push_notification(crate::failure(format!("Could not cancel Android setup: {error}")), cx);
        return;
      }
    }
    window.close_dialog(cx);
  }
}

// Render the installer output as text and map each visible prompt to native buttons.
impl Render for AndroidSetupDialog {
  /// Show the download confirmation, current license decision, or final status.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let running = self.session.is_some();
    let initial = !running && !self.finished;
    // Give successful setup a primary completion action while keeping cancellation and failure distinct.
    let complete = self.finished && !self.failed;
    let reviewing = self.licenses.is_some();
    // Extract the latest SDK percentage without displaying its terminal progress bar.
    let progress = self.output.lines().last().and_then(|line| {
      let (_, text) = line.split_once(']')?;
      let (percentage, step) = text.trim().split_once('%')?;
      Some((percentage.parse::<f32>().ok()?, step.trim()))
    });
    let muted = cx.theme().muted_foreground;
    v_flex()
      .gap_3()
      .when(initial, |body| {
        body.child(Label::new("This setup downloads Android SDK tools and a system image (several GB).")).child(
          Button::new("android-sdk-terms").ghost().label("Read Google’s Android SDK terms").on_click(|_, _, cx| {
            cx.open_url("https://developer.android.com/studio/terms");
          }),
        )
      })
      .when(!initial, |body| {
        body.child(Label::new(match (self.finished, self.failed, reviewing) {
          (true, true, _) => "Setup did not complete. Review the details below.",
          (true, false, _) => "Setup complete.",
          (_, _, true) => "Review the Android SDK licenses before accepting them and continuing.",
          _ => "Preparing and installing Android SDK components…",
        }))
      })
      .when(running && !reviewing, |body| {
        body
          .when_some(progress, |body, (percent, step)| {
            body.child(Label::new(format!("{percent:.0}% {step}")).text_sm()).child(Progress::new("android-setup-progress").value(percent))
          })
          .when(progress.is_none(), |body| body.child(Progress::new("android-setup-progress").loading(true)))
      })
      .when_some(self.licenses.clone(), |body, licenses| {
        body.child(v_flex().w_full().max_h_64().p_2().child(Label::new(licenses).text_sm()).overflow_y_scrollbar().id("android-sdk-licenses"))
      })
      .when(!initial && !reviewing && !self.output.is_empty(), |body| {
        body.child(Button::new("android-setup-details").ghost().label(if self.details { "Hide details" } else { "Show details" }).on_click(
          cx.listener(|this, _, _, cx| {
            this.details = !this.details;
            cx.notify();
          }),
        ))
      })
      .when(self.details && !reviewing, |body| {
        body.child(
          v_flex()
            .w_full()
            .max_h_64()
            .p_2()
            .child(Label::new(self.output.clone()).text_sm().text_color(muted))
            .overflow_y_scrollbar()
            .id("android-setup-output"),
        )
      })
      .child(
        h_flex()
          .justify_end()
          .gap_2()
          .child(
            Button::new("android-setup-close")
              .outline()
              .when(complete, |button| button.primary())
              .label(if complete {
                "Complete"
              } else if running {
                "Cancel setup"
              } else if initial {
                "Cancel"
              } else {
                "Close"
              })
              .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
          )
          .when(initial, |row| {
            row.child(Button::new("android-setup-start").primary().label("Continue").on_click(cx.listener(|this, _, _, cx| this.start(cx))))
          })
          .when(reviewing, |row| {
            row.child(
              Button::new("android-license-accept")
                .primary()
                .label("Accept all and install")
                .on_click(cx.listener(|this, _, _, cx| this.accept_licenses(cx))),
            )
          }),
      )
  }
}
