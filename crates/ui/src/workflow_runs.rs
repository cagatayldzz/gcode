//! The workflow runs of the open repository (GitHub Actions): runs with their status, jobs, job logs, and rerun or cancel after a
//! confirmation. All requests run off the interface thread.

use crate::strings::{tr, trf};
use crate::theme::FONT_SIZE_SM;
use gpui_kit::{
  component::{
    button::Button, h_flex, label::Label, notification::Notification, v_flex, ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
  },
  prelude::FluentBuilder as _,
  *,
};
use ws_hosting::{JobLog, PageCursor, WorkflowJob, WorkflowRun};

/// The lines of a log the dialog shows; the log is read up to `ws_hosting::LOG_LIMIT` and this is its end.
const LOG_LINES: usize = 200;

/// A run opened to show its jobs and, once asked for, the log of one of them.
struct Detail {
  run: WorkflowRun,
  jobs: Vec<WorkflowJob>,
  log: Option<(String, JobLog)>,
}

/// The dashboard: the list of runs, or one run's detail.
pub(crate) struct WorkflowRuns {
  accounts: ws_hosting::Accounts,
  remote_url: String,
  runs: Vec<WorkflowRun>,
  next: Option<PageCursor>,
  detail: Option<Detail>,
  /// A request is in flight, so the controls that would start another one wait.
  busy: bool,
  /// The last failure, with what to do about it.
  error: Option<SharedString>,
  _task: Option<Task<()>>,
}

impl WorkflowRuns {
  /// Open the dashboard for a repository and read its first page.
  pub(crate) fn new(accounts: ws_hosting::Accounts, remote_url: String, cx: &mut Context<Self>) -> Self {
    let mut this = Self { accounts, remote_url, runs: Vec::new(), next: None, detail: None, busy: false, error: None, _task: None };
    this.load(false, cx);
    this
  }

  // The connection and repository of the open project, or why there is none.
  fn target(&self) -> Result<(ws_hosting::Connection, ws_hosting::RepoRef), String> {
    self.accounts.for_remote(&self.remote_url, &self.accounts.keychain()).ok_or_else(|| {
      tr("No connected account serves this repository, or its token is missing from the Keychain. Connect it in Settings → Git accounts.").to_string()
    })
  }

  // Runs `work` in the background and gives its result to `done`, which also ends the busy state.
  fn run<T: Send + 'static>(
    &mut self,
    cx: &mut Context<Self>,
    work: impl FnOnce(ws_hosting::Connection, ws_hosting::RepoRef) -> Result<T, ws_hosting::HostingError> + Send + 'static,
    done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
  ) {
    if self.busy {
      return;
    }
    let (connection, repository) = match self.target() {
      Ok(target) => target,
      Err(message) => {
        self.error = Some(message.into());
        cx.notify();
        return;
      }
    };
    self.busy = true;
    self.error = None;
    let task = cx.background_executor().spawn(async move { work(connection, repository) });
    self._task = Some(cx.spawn(async move |this, cx| {
      let result = task.await;
      let _ = this.update(cx, |this, cx| {
        this.busy = false;
        match result {
          Ok(value) => done(this, value, cx),
          Err(error) => {
            // The message already says what happened; the advice says what to do about it.
            this.error = Some(error.user_message().into());
          }
        }
        cx.notify();
      });
    }));
  }

  /// Read the first page, or the next one.
  fn load(&mut self, more: bool, cx: &mut Context<Self>) {
    let cursor = if more { self.next.clone() } else { None };
    if more && cursor.is_none() {
      return;
    }
    self.run(
      cx,
      move |connection, repository| ws_hosting::workflow_run_page(&connection, &repository, cursor.as_ref()),
      move |this, page, _| {
        if !more {
          this.runs.clear();
        }
        this.runs.extend(page.items);
        this.next = page.next;
        this.error = page.status.map(Into::into);
      },
    );
  }

  /// Show the jobs of a run.
  fn open(&mut self, run: WorkflowRun, cx: &mut Context<Self>) {
    let id = run.id;
    self.run(
      cx,
      move |connection, repository| ws_hosting::workflow_jobs(&connection, &repository, id),
      move |this, jobs, _| this.detail = Some(Detail { run, jobs, log: None }),
    );
  }

  /// Read the end of the log of one job.
  fn show_log(&mut self, job: WorkflowJob, cx: &mut Context<Self>) {
    let (id, name) = (job.id, job.name);
    self.run(
      cx,
      move |connection, repository| ws_hosting::job_log(&connection, &repository, id),
      move |this, log, _| {
        if let Some(detail) = this.detail.as_mut() {
          detail.log = Some((name, log));
        }
      },
    );
  }

  /// Ask for confirmation, then rerun (`cancel` false) or cancel a run and read the list again.
  fn change(&mut self, run: WorkflowRun, cancel: bool, window: &mut Window, cx: &mut Context<Self>) {
    let (verb, detail) = if cancel {
      (tr("Cancel"), tr("The jobs that are running stop; the ones that finished stay as they are."))
    } else {
      (tr("Rerun"), tr("A new attempt of every job starts and uses the repository's runners."))
    };
    // Whether a token may change runs cannot be asked without changing one, so what it needs is said before the request.
    let detail = trf("{detail} The token needs Actions: Read and write (a classic token: the `repo` scope).", &[&detail]);
    let answer = window.prompt(
      PromptLevel::Warning,
      &trf("{verb} the run \"{}\"?", &[&verb, &(if run.title.is_empty() { &run.name } else { &run.title })]),
      Some(&detail),
      &[PromptButton::ok(verb), PromptButton::cancel(tr("Keep as is"))],
      cx,
    );
    cx.spawn_in(window, async move |this, cx| {
      if answer.await != Ok(0) {
        return;
      }
      let _ = this.update_in(cx, |this, window, cx| {
        let id = run.id;
        this.run(
          cx,
          move |connection, repository| {
            if cancel {
              ws_hosting::cancel_workflow_run(&connection, &repository, id)
            } else {
              ws_hosting::rerun_workflow_run(&connection, &repository, id)
            }
          },
          |this, (), cx| {
            this.detail = None;
            this.busy = false;
            this.load(false, cx);
          },
        );
        window.push_notification(Notification::info(trf("{verb} requested. The list updates when GitHub has started it.", &[&verb])), cx);
      });
    })
    .detach();
  }
}

// The words and mark for a run or job: how it ended, or how far it is.
fn state(status: &str, conclusion: Option<&str>) -> (&'static str, String) {
  match (status, conclusion) {
    ("completed", Some("success")) => ("✓", tr("Succeeded").into()),
    ("completed", Some("failure" | "timed_out")) => ("✕", tr("Failed").into()),
    ("completed", Some("cancelled")) => ("⊘", tr("Cancelled").into()),
    ("completed", Some(other)) => ("•", other.replace('_', " ")),
    ("in_progress", _) => ("◔", tr("Running").into()),
    ("queued" | "waiting" | "pending", _) => ("◌", tr("Queued").into()),
    (other, _) => ("•", other.replace('_', " ")),
  }
}

impl Render for WorkflowRuns {
  /// The list of runs, or one run's jobs and log.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let error = self.error.clone().map(|error| crate::components::feedback(crate::components::Feedback::Error, error, cx));
    let body = if let Some(detail) = &self.detail {
      let run = detail.run.clone();
      let jobs = detail.jobs.iter().map(|job| {
        let (mark, words) = state(&job.status, job.conclusion.as_deref());
        let failed: Vec<&str> = job
          .steps
          .iter()
          .filter(|step| matches!(step.conclusion.as_deref(), Some("failure" | "timed_out")))
          .map(|step| step.name.as_str())
          .collect();
        let owned = job.clone();
        v_flex()
          .gap_0p5()
          .child(
            h_flex().justify_between().child(Label::new(trf("{mark} {} · {words}", &[&mark, &job.name, &words]))).child(
              Button::new(("job-log", job.id))
                .small()
                .label("Log")
                .disabled(self.busy)
                .on_click(cx.listener(move |this, _, _, cx| this.show_log(owned.clone(), cx))),
            ),
          )
          .when(!failed.is_empty(), |column| {
            column.child(Label::new(trf("Failed: {}", &[&(failed.join(", "))])).text_size(FONT_SIZE_SM).text_color(muted))
          })
      });
      let log = detail.log.as_ref().map(|(name, log)| {
        let lines: Vec<&str> = log.text.lines().collect();
        let shown = lines[lines.len().saturating_sub(LOG_LINES)..].join("\n");
        let note = if log.truncated { tr("The start of this log was left out because it is long.") } else { "" };
        v_flex()
          .gap_1()
          .child(Label::new(trf("Log of {name}", &[&name])).font_weight(FontWeight::SEMIBOLD))
          .child(Label::new(note).text_size(FONT_SIZE_SM).text_color(muted))
          .child(
            div()
              .id("workflow-log")
              .max_h_64()
              .overflow_y_scroll()
              .p_2()
              .rounded_md()
              .bg(cx.theme().muted)
              .font_family(cx.theme().mono_font_family.clone())
              .text_size(FONT_SIZE_SM)
              .child(shown),
          )
      });
      let (cancel_run, rerun_run) = (run.clone(), run.clone());
      let finished = run.status == "completed";
      v_flex()
        .gap_3()
        .child(
          h_flex()
            .gap_2()
            .child(Button::new("back-to-runs").small().label(tr("Back")).on_click(cx.listener(|this, _, _, cx| {
              this.detail = None;
              cx.notify();
            })))
            .child(Label::new(if run.title.is_empty() { run.name.clone() } else { run.title.clone() }).font_weight(FontWeight::SEMIBOLD))
            .child(div().flex_1())
            .child(
              Button::new("rerun-run")
                .small()
                .label(tr("Rerun"))
                .disabled(self.busy || !finished)
                .on_click(cx.listener(move |this, _, window, cx| this.change(rerun_run.clone(), false, window, cx))),
            )
            .child(
              Button::new("cancel-run")
                .small()
                .label(tr("Cancel run"))
                .disabled(self.busy || finished)
                .on_click(cx.listener(move |this, _, window, cx| this.change(cancel_run.clone(), true, window, cx))),
            ),
        )
        .children(jobs)
        .children(log)
        .into_any_element()
    } else {
      let rows = self.runs.iter().map(|run| {
        let (mark, words) = state(&run.status, run.conclusion.as_deref());
        let opened = run.clone();
        h_flex()
          .gap_3()
          .py_1()
          .child(
            v_flex()
              .flex_1()
              .min_w_0()
              .child(Label::new(format!("{mark} {}", if run.title.is_empty() { &run.name } else { &run.title })))
              .child(Label::new(format!("{} · {} · {} · {words}", run.name, run.branch, run.event)).text_size(FONT_SIZE_SM).text_color(muted)),
          )
          .child(
            Button::new(("open-run", run.id))
              .small()
              .label(tr("Jobs"))
              .disabled(self.busy)
              .on_click(cx.listener(move |this, _, _, cx| this.open(opened.clone(), cx))),
          )
      });
      v_flex()
        .gap_2()
        .child(v_flex().id("workflow-runs").max_h_96().overflow_y_scroll().children(rows).when(self.runs.is_empty() && !self.busy, |list| {
          list.child(crate::components::feedback(crate::components::Feedback::Empty, tr("No workflow runs."), cx))
        }))
        .child(
          h_flex()
            .gap_2()
            .child(
              Button::new("reload-runs")
                .small()
                .label(tr("Refresh"))
                .disabled(self.busy)
                .on_click(cx.listener(|this, _, _, cx| this.load(false, cx))),
            )
            .child(
              Button::new("more-runs")
                .small()
                .label(tr("Load more"))
                .disabled(self.busy || self.next.is_none())
                .on_click(cx.listener(|this, _, _, cx| this.load(true, cx))),
            )
            .when(self.busy, |row| row.child(crate::components::feedback(crate::components::Feedback::Loading, tr("Loading"), cx))),
        )
        .into_any_element()
    };
    v_flex().gap_3().children(error).child(body)
  }
}
