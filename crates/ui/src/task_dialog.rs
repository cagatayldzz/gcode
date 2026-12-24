//! The dialog of a long job an extension asked for (see `ws_extensions::Task`): the user agrees first, then follows its progress and
//! its details, answers its questions, and may cancel. The job runs on a thread of its own and talks to the dialog through messages.

use crate::strings::{tr, trf};
use futures::{channel::mpsc, StreamExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    progress::Progress,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    v_flex, ActiveTheme as _, Icon, Sizable as _, WindowExt as _,
  },
  *,
};
use std::sync::{
  atomic::{AtomicBool, Ordering},
  mpsc as blocking, Arc,
};
use ws_extensions::{Task as ExtensionTask, TaskIo};

/// How many of the latest lines are shown under a running step.
const LATEST_LINES: usize = 3;

/// The most lines of details the dialog keeps; older ones are dropped.
const MAX_LOG_LINES: usize = 400;

/// What the job tells the dialog.
enum Message {
  Log(String),
  Progress(Option<f32>, String),
  /// The job reached this one of its steps.
  Step(usize),
  /// A question with the text to read first; the answer goes back through `reply`.
  Review {
    prompt: String,
    text: String,
    reply: blocking::Sender<bool>,
  },
  Done(Result<(), String>),
}

/// The job's side of the conversation.
struct Channel {
  sender: mpsc::UnboundedSender<Message>,
  cancelled: Arc<AtomicBool>,
}

impl TaskIo for Channel {
  /// Adds a line to the details.
  fn log(&mut self, line: &str) {
    let _ = self.sender.unbounded_send(Message::Log(line.to_string()));
  }

  /// Says which step the job is at.
  fn step(&mut self, index: usize) {
    let _ = self.sender.unbounded_send(Message::Step(index));
  }

  /// Reports how far the job is.
  fn progress(&mut self, percent: Option<f32>, step: &str) {
    let _ = self.sender.unbounded_send(Message::Progress(percent, step.to_string()));
  }

  /// Asks the user and waits for the answer; a dialog that is gone counts as a "no".
  fn review(&mut self, prompt: &str, text: &str) -> bool {
    let (reply, answer) = blocking::channel();
    let asked = self.sender.unbounded_send(Message::Review { prompt: prompt.to_string(), text: text.to_string(), reply });
    asked.is_ok() && answer.recv().unwrap_or(false)
  }

  /// Whether the user cancelled.
  fn cancelled(&self) -> bool {
    self.cancelled.load(Ordering::Acquire)
  }
}

/// What runs when a job is over.
type EndHandler = Box<dyn FnOnce(&mut App)>;

/// What the dialog is doing.
enum Phase {
  /// Waiting for the user to agree to the job.
  Asking,
  Running,
  /// The job asked a question and waits for the answer.
  Reviewing {
    prompt: SharedString,
    text: SharedString,
    reply: blocking::Sender<bool>,
  },
  Finished(Result<(), SharedString>),
}

/// The dialog of one job.
pub(crate) struct TaskDialog {
  task: Arc<dyn ExtensionTask>,
  phase: Phase,
  percent: Option<f32>,
  step: SharedString,
  /// The step of the job's list it is at.
  reached: usize,
  log: Vec<String>,
  details: bool,
  cancelled: Arc<AtomicBool>,
  /// Runs once when the job has ended or the dialog was closed, so that the extension can read what changed.
  on_end: Option<EndHandler>,
  _events: Option<Task<()>>,
}

impl TaskDialog {
  /// A dialog that asks before running `task`; `on_end` runs when it is over.
  pub(crate) fn new(task: Arc<dyn ExtensionTask>, on_end: impl FnOnce(&mut App) + 'static) -> Self {
    Self {
      task,
      phase: Phase::Asking,
      percent: None,
      step: SharedString::default(),
      reached: 0,
      log: Vec::new(),
      details: false,
      cancelled: Arc::new(AtomicBool::new(false)),
      on_end: Some(Box::new(on_end)),
      _events: None,
    }
  }

  /// Starts the job after the user agreed, and follows its messages.
  fn start(&mut self, cx: &mut Context<Self>) {
    self.phase = Phase::Running;
    let (sender, mut receiver) = mpsc::unbounded();
    let (task, cancelled) = (self.task.clone(), self.cancelled.clone());
    // The job blocks on tools and downloads, so it has a thread of its own rather than a place on the interface's executor.
    std::thread::spawn(move || {
      let mut channel = Channel { sender: sender.clone(), cancelled };
      let result = task.run(&mut channel);
      let _ = sender.unbounded_send(Message::Done(result));
    });
    self._events = Some(cx.spawn(async move |this, cx| {
      while let Some(message) = receiver.next().await {
        if this.update(cx, |this, cx| this.receive(message, cx)).is_err() {
          break;
        }
      }
    }));
    cx.notify();
  }

  /// Takes one message of the job.
  fn receive(&mut self, message: Message, cx: &mut Context<Self>) {
    match message {
      Message::Log(line) => {
        self.log.push(line);
        if self.log.len() > MAX_LOG_LINES {
          self.log.drain(..self.log.len() - MAX_LOG_LINES);
        }
      }
      Message::Progress(percent, step) => {
        self.percent = percent;
        self.step = step.into();
      }
      Message::Step(index) => {
        self.reached = index;
        // The bar belongs to the step that is starting.
        self.percent = None;
        self.step = SharedString::default();
      }
      Message::Review { prompt, text, reply } => self.phase = Phase::Reviewing { prompt: prompt.into(), text: text.into(), reply },
      Message::Done(result) => {
        self.details = result.is_err();
        self.phase = Phase::Finished(result.map_err(SharedString::from));
        self.finish(cx);
      }
    }
    cx.notify();
  }

  /// Answers the question of the job.
  fn answer(&mut self, accepted: bool, cx: &mut Context<Self>) {
    if let Phase::Reviewing { reply, .. } = std::mem::replace(&mut self.phase, Phase::Running) {
      let _ = reply.send(accepted);
    }
    cx.notify();
  }

  /// Tells the extension the job is over, once.
  fn finish(&mut self, cx: &mut Context<Self>) {
    if let Some(on_end) = self.on_end.take() {
      cx.defer(on_end);
    }
  }

  /// Stops a running job and closes the dialog.
  fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.cancelled.store(true, Ordering::Release);
    // A job that waits for an answer is unblocked with a "no".
    if let Phase::Reviewing { reply, .. } = &self.phase {
      let _ = reply.send(false);
    }
    self.finish(cx);
    window.close_dialog(cx);
  }
}

impl TaskDialog {
  /// The steps of the job as a list: the ones done are checked, the one at work turns and carries what it is doing, its bar and the
  /// latest lines it wrote, and the ones ahead wait.
  fn step_list(&self, steps: Vec<(String, String)>, cx: &App) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let succeeded = matches!(self.phase, Phase::Finished(Ok(())));
    let failed = matches!(self.phase, Phase::Finished(Err(_)));
    let working = matches!(self.phase, Phase::Running | Phase::Reviewing { .. });
    let started = !matches!(self.phase, Phase::Asking);
    v_flex().gap_3().children(steps.into_iter().enumerate().map(|(index, (name, detail))| {
      let done = succeeded || (started && index < self.reached);
      let current = started && !succeeded && index == self.reached;
      let mark = if done {
        Icon::empty().path("icons/circle-check.svg").size_5().text_color(theme.success).into_any_element()
      } else if current && failed {
        Icon::empty().path("icons/circle-x.svg").size_5().text_color(theme.danger).into_any_element()
      } else if current && working {
        Spinner::new().small().into_any_element()
      } else {
        div()
          .size_5()
          .flex()
          .items_center()
          .justify_center()
          .rounded_full()
          .border_1()
          .border_color(theme.border)
          .text_xs()
          .text_color(muted)
          .child((index + 1).to_string())
          .into_any_element()
      };
      let latest = self.log.iter().rev().take(LATEST_LINES).rev().cloned().collect::<Vec<_>>();
      h_flex().gap_3().items_start().child(div().flex_none().w_5().pt_0p5().child(mark)).child(
        v_flex()
          .flex_1()
          .min_w_0()
          .gap_1()
          .child(Label::new(tr(&name).to_string()).font_weight(FontWeight::MEDIUM).when(!done && !current, |label| label.text_color(muted)))
          .child(div().text_sm().text_color(muted).child(tr(&detail).to_string()))
          .when(current && working, |step| {
            step
              .when(!self.step.is_empty(), |step| step.child(div().text_sm().child(tr(&self.step).to_string())))
              .child(match self.percent {
                Some(percent) => Progress::new("task-progress").value(percent),
                None => Progress::new("task-progress").loading(true),
              })
              .children(latest.into_iter().map(|line| div().truncate().text_xs().text_color(muted).child(line)))
          }),
      )
    }))
  }
}

impl Render for TaskDialog {
  /// Show the question before the job, its progress and details while it runs, and how it ended.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let asking = matches!(self.phase, Phase::Asking);
    let running = matches!(self.phase, Phase::Running);
    let reviewing = matches!(self.phase, Phase::Reviewing { .. });
    let finished = match &self.phase {
      Phase::Finished(result) => Some(result.clone()),
      _ => None,
    };
    let succeeded = matches!(finished, Some(Ok(())));
    let terms = self.task.terms();
    let muted = cx.theme().muted_foreground;
    let steps = self.task.steps();
    let listed = !steps.is_empty();
    let status: SharedString = match &self.phase {
      Phase::Asking => tr(&self.task.intro()).to_string().into(),
      Phase::Running if listed => trf("taskDialogStepOf", &[&(self.reached + 1), &steps.len()]).into(),
      Phase::Running => {
        if self.step.is_empty() {
          tr("commonWorking").into()
        } else {
          tr(&self.step).to_string().into()
        }
      }
      Phase::Reviewing { prompt, .. } => tr(prompt).to_string().into(),
      Phase::Finished(Ok(())) => tr("taskDialogDone").into(),
      Phase::Finished(Err(message)) => tr(message).to_string().into(),
    };
    let details = self.log.join("\n");
    v_flex()
      .gap_3()
      .child(Label::new(status))
      .when(listed && !reviewing, |body| body.child(self.step_list(steps, cx)))
      .when_some(terms.filter(|_| asking), |body, (label, url)| {
        body.child(Button::new("task-terms").ghost().label(tr(&label).to_string()).on_click(move |_, _, cx| cx.open_url(&url)))
      })
      .when(running && !listed, |body| match self.percent {
        Some(percent) => body.child(Progress::new("task-progress").value(percent)),
        None => body.child(Progress::new("task-progress").loading(true)),
      })
      .when_some(
        match &self.phase {
          Phase::Reviewing { text, .. } => Some(text.clone()),
          _ => None,
        },
        |body, text| body.child(v_flex().w_full().max_h_64().p_2().child(Label::new(text).text_sm()).overflow_y_scrollbar().id("task-review")),
      )
      .when(!asking && !reviewing && !details.is_empty(), |body| {
        body.child(
          Button::new("task-details").ghost().label(if self.details { tr("taskDialogHideDetails") } else { tr("taskDialogShowDetails") }).on_click(
            cx.listener(|this, _, _, cx| {
              this.details = !this.details;
              cx.notify();
            }),
          ),
        )
      })
      .when(self.details && !reviewing && !details.is_empty(), |body| {
        body.child(v_flex().w_full().max_h_64().p_2().child(Label::new(details).text_sm().text_color(muted)).overflow_y_scrollbar().id("task-output"))
      })
      .child(
        h_flex()
          .justify_end()
          .gap_2()
          .child(
            Button::new("task-close")
              .outline()
              .when(succeeded, |button| button.primary())
              .label(if succeeded {
                tr("taskDialogComplete")
              } else if running || reviewing || asking {
                tr("commonCancel")
              } else {
                tr("commonClose")
              })
              .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
          )
          .when(asking, |row| {
            row.child(Button::new("task-start").primary().label(tr("commonContinue")).on_click(cx.listener(|this, _, _, cx| this.start(cx))))
          })
          .when(reviewing, |row| {
            row.child(
              Button::new("task-accept")
                .primary()
                .label(tr("taskDialogAcceptAndContinue"))
                .on_click(cx.listener(|this, _, _, cx| this.answer(true, cx))),
            )
          }),
      )
  }
}
