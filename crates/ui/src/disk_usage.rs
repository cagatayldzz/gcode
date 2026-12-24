//! The disk usage of the projects folder in Settings: what each project takes, how much of it a build generates again, and the
//! button that removes those folders.

use crate::strings::{tr, trf};
use crate::{
  components::{display_path, size_label, CenteredModal as _},
  settings::SettingsModel,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariant},
    h_flex,
    label::Label,
    notification::Notification,
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _,
  },
  *,
};
use std::{cmp::Reverse, path::PathBuf};
use ws_disk::Usage;

/// The scan of the projects folder and the cleaning of what it finds.
pub(crate) struct DiskUsage {
  model: Entity<SettingsModel>,
  /// The projects folder when none is chosen.
  fallback_dir: PathBuf,
  /// The folder of the last scan.
  root: Option<PathBuf>,
  /// One entry per project, the largest first.
  results: Vec<Usage>,
  /// Projects scanned so far and how many there are, while a scan runs.
  progress: Option<(usize, usize)>,
  /// Whether a cleaning runs in the background.
  cleaning: bool,
  /// The running scan or cleaning, kept on its owner so closing the page stops it.
  job: Option<Task<()>>,
}

impl DiskUsage {
  /// Prepares the view; nothing is measured until the user asks, because walking a large folder takes a while.
  pub fn new(model: Entity<SettingsModel>, fallback_dir: PathBuf) -> Self {
    Self { model, fallback_dir, root: None, results: Vec::new(), progress: None, cleaning: false, job: None }
  }

  /// The folder to measure: the chosen projects folder, or the default one.
  fn folder(&self, cx: &App) -> PathBuf {
    self.model.read(cx).preferences.projects_dir.clone().unwrap_or_else(|| self.fallback_dir.clone())
  }

  /// Measures every project of the folder one after the other in the background, showing each as soon as it is done.
  fn scan(&mut self, cx: &mut Context<Self>) {
    let root = self.folder(cx);
    self.root = Some(root.clone());
    self.results.clear();
    self.progress = Some((0, 0));
    cx.notify();
    self.job = Some(cx.spawn(async move |this, cx| {
      let parent = root.clone();
      let folders = cx.background_spawn(async move { ws_disk::project_folders(&parent) }).await;
      this
        .update(cx, |this, cx| {
          this.progress = Some((0, folders.len()));
          cx.notify();
        })
        .ok();
      for folder in folders {
        let usage = cx.background_spawn(async move { ws_disk::scan(&folder) }).await;
        // A closed page drops the entity, which ends the loop.
        if this
          .update(cx, |this, cx| {
            this.results.push(usage);
            this.results.sort_by_key(|usage| Reverse(usage.total));
            if let Some((done, _)) = this.progress.as_mut() {
              *done += 1;
            }
            cx.notify();
          })
          .is_err()
        {
          return;
        }
      }
      this
        .update(cx, |this, cx| {
          this.progress = None;
          cx.notify();
        })
        .ok();
    }));
  }

  /// Asks before removing the generated folders of `projects`, naming what goes and what stays.
  fn confirm_clean(&mut self, projects: Vec<Usage>, window: &mut Window, cx: &mut Context<Self>) {
    let folders: usize = projects.iter().map(|usage| usage.artifacts.len()).sum();
    let bytes: u64 = projects.iter().map(Usage::reclaimable).sum();
    if folders == 0 {
      return;
    }
    let title = SharedString::from(trf("Remove {folders} generated folder(s), {}?", &[&folders, &size_label(bytes)]));
    let list = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (list, projects) = (list.clone(), projects.clone());
      alert
        .centered_modal()
        .title(title.clone())
        .description(
          tr("Only folders that a build creates again (target, node_modules, dist…) and that Git ignores are removed. Your source files are not touched. The next build takes longer."),
        )
        .confirm()
        .ok_text(tr("Remove"))
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
          // Only the confirmed press removes anything.
          list.update(cx, |this, cx| this.clean(projects.clone(), window, cx));
          true
        })
    });
  }

  /// Removes the generated folders in the background, measures the projects again and reports what was freed.
  fn clean(&mut self, projects: Vec<Usage>, window: &mut Window, cx: &mut Context<Self>) {
    self.cleaning = true;
    cx.notify();
    self.job = Some(cx.spawn_in(window, async move |this, cx| {
      let outcome = cx
        .background_spawn(async move {
          let (mut freed, mut failed, mut usages) = (0, Vec::new(), Vec::new());
          for project in projects {
            let paths: Vec<PathBuf> = project.artifacts.iter().map(|artifact| artifact.path.clone()).collect();
            let report = ws_disk::clean(&project.root, &paths);
            freed += report.freed;
            failed.extend(report.failed);
            usages.push(ws_disk::scan(&project.root));
          }
          (freed, failed, usages)
        })
        .await;
      this
        .update_in(cx, |this, window, cx| {
          let (freed, failed, usages) = outcome;
          // The measured projects replace their earlier entries.
          for usage in usages {
            this.results.retain(|existing| existing.root != usage.root);
            this.results.push(usage);
          }
          this.results.sort_by_key(|usage| Reverse(usage.total));
          this.cleaning = false;
          window.push_notification(Notification::info(trf("Freed {}.", &[&size_label(freed)])), cx);
          if !failed.is_empty() {
            window.push_notification(crate::failure(trf("Kept: {}", &[&(failed.join("; "))])), cx);
          }
          cx.notify();
        })
        .ok();
    }));
  }

  /// One project: its name and path, what it takes, what could go, and the button that removes it.
  fn project_row(&self, usage: &Usage, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let name = usage.root.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let reclaimable = usage.reclaimable();
    // "Rust build 12 GB · Node modules 1 GB": the kinds, summed, largest first.
    let mut kinds: Vec<(&'static str, u64)> = Vec::new();
    for artifact in &usage.artifacts {
      match kinds.iter_mut().find(|(kind, _)| *kind == artifact.kind) {
        Some((_, bytes)) => *bytes += artifact.bytes,
        None => kinds.push((artifact.kind, artifact.bytes)),
      }
    }
    let detail = kinds.iter().map(|(kind, bytes)| format!("{kind} {}", size_label(*bytes))).collect::<Vec<_>>().join(" · ");
    let share = if usage.total == 0 { 0. } else { reclaimable as f32 / usage.total as f32 };
    let project = usage.clone();
    h_flex()
      .id(SharedString::from(format!("disk-{}", usage.root.display())))
      .gap_4()
      .px_4()
      .py_2()
      .items_center()
      .child(
        v_flex().flex_1().min_w_0().gap_0p5().child(Label::new(name).font_weight(FontWeight::MEDIUM)).child(
          Label::new(if detail.is_empty() { SharedString::from(tr("Nothing to clean")) } else { detail.into() })
            .text_size(FONT_SIZE_SM)
            .text_color(palette.text_secondary),
        ),
      )
      .child(v_flex().items_end().child(Label::new(size_label(usage.total))).when(reclaimable > 0, |column| {
        column.child(Label::new(trf("{}% can go", &[&((share * 100.).round())])).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
      }))
      .child(div().w_40().flex_none().when(reclaimable > 0, |cell| {
        cell.child(
          Button::new(SharedString::from(format!("disk-clean-{}", usage.root.display())))
            .label(trf("Clean {}", &[&size_label(reclaimable)]))
            .small()
            .outline()
            .disabled(self.cleaning || self.progress.is_some())
            .on_click(cx.listener(move |this, _, window, cx| this.confirm_clean(vec![project.clone()], window, cx))),
        )
      }))
  }
}

impl Render for DiskUsage {
  /// The heading with the scan and clean buttons, the totals, then one row per project.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let theme = cx.theme().clone();
    let total: u64 = self.results.iter().map(|usage| usage.total).sum();
    let reclaimable: u64 = self.results.iter().map(Usage::reclaimable).sum();
    let scanning = self.progress.is_some();
    let status: SharedString = match (self.progress, &self.root) {
      (Some((done, count)), _) => trf("Measuring… {done} of {count} projects", &[&done, &count]).into(),
      (None, Some(root)) if !self.results.is_empty() => trf(
        "{} in {} projects of {}; {} can be generated again.",
        &[&size_label(total), &self.results.len(), &display_path(root), &size_label(reclaimable)],
      )
      .into(),
      (None, Some(root)) => trf("No project folders in {}.", &[&display_path(root)]).into(),
      (None, None) => tr("Measure what each project takes and how much of it a build generates again.").into(),
    };
    let rows: Vec<_> = self.results.clone();
    let all = self.results.iter().filter(|usage| !usage.artifacts.is_empty()).cloned().collect::<Vec<_>>();
    v_flex()
      .gap_3()
      .child(
        h_flex()
          .gap_4()
          .items_center()
          .child(
            v_flex()
              .flex_1()
              .min_w_0()
              .child(Label::new(tr("Disk usage")).font_weight(FontWeight::SEMIBOLD))
              .child(Label::new(status).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground)),
          )
          .child(
            Button::new("disk-scan")
              .label(if self.root.is_some() { tr("Measure again") } else { tr("Measure") })
              .icon(Icon::empty().path("icons/folder-sync.svg"))
              .small()
              .outline()
              .disabled(scanning || self.cleaning)
              .on_click(cx.listener(|this, _, _, cx| this.scan(cx))),
          )
          .when(reclaimable > 0, |bar| {
            bar.child(
              Button::new("disk-clean-all")
                .label(trf("Clean all ({})", &[&size_label(reclaimable)]))
                .icon(Icon::empty().path("icons/trash.svg"))
                .small()
                .outline()
                .disabled(scanning || self.cleaning)
                .on_click(cx.listener(move |this, _, window, cx| this.confirm_clean(all.clone(), window, cx))),
            )
          }),
      )
      .when(!rows.is_empty(), |page| {
        let last = rows.len() - 1;
        page.child(
          v_flex().w_full().rounded_md().border_1().border_color(palette.border).overflow_hidden().children(rows.iter().enumerate().map(
            |(index, usage)| div().when(index < last, |cell| cell.border_b_1().border_color(palette.border)).child(self.project_row(usage, cx)),
          )),
        )
      })
  }
}
