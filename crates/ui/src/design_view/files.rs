//! The earlier versions of the design on screen, and saving the pictures it carries.

use super::*;

/// Keeps a state of a design in its history.
pub(super) fn keep(history: &DesignHistory, file: &Path, document: &Document, change: DesignChange) -> std::io::Result<()> {
  history.record(file, &document.value.to_string(), &document.assets, change)
}

impl DesignView {
  /// Keeps the document as a version, off the interface thread.
  pub(super) fn record(&mut self, change: DesignChange, cx: &mut Context<Self>) {
    let (Some(document), Some(file)) = (self.document.clone(), self.file.clone()) else { return };
    let history = self.history.clone();
    let before = self.recording.take();
    self.recording = Some(cx.spawn(async move |this, cx| {
      if let Some(before) = before {
        before.await;
      }
      let kept = cx.background_executor().spawn(async move { keep(&history, &file, &document, change) }).await;
      let _ = this.update(cx, |this, cx| {
        if let Err(error) = &kept {
          ws_activity::error("design", || format!("a version was not kept: {error}"));
        }
        this.history_error = kept.err().map(|error| trf("designVersionNotKept", &[&error]).into());
        cx.notify();
      });
    }));
  }

  /// Brings an earlier version back, as one change that can be taken back.
  pub(super) fn restore(&mut self, version: DesignVersion, window: &mut Window, cx: &mut Context<Self>) {
    // What is on screen now is written and kept first.
    self.flush(cx);
    let Some(file) = self.file.clone() else { return };
    let read = self.history.read(&file, version).map_err(|error| error.to_string());
    let restored = read.and_then(|(text, assets)| {
      let mut document = Document::parse(&text)?;
      document.assets = Arc::new(assets);
      Ok(document)
    });
    let mut restored = match restored {
      Ok(restored) => restored,
      Err(error) => return window.push_notification(crate::failure(trf("designVersionNotRead", &[&error])), cx),
    };
    if let Some(current) = &self.document {
      restored.keep_assets(&current.assets);
    }
    self.remember();
    let pages = restored.pages();
    if !pages.iter().any(|(id, _)| *id == self.page) {
      self.page = pages.first().map(|(id, _)| id.clone()).unwrap_or_default();
      self.fitted = false;
    }
    self.writing = None;
    self.selection = self.selection.take().filter(|target| restored.get(target).is_some());
    self.document = Some(restored);
    self.change = DesignChange::Restored;
    self.fit_once();
    self.changed(window, cx);
  }

  /// Where a save dialog starts.
  pub(super) fn downloads(&self) -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).map(|home| home.join("Downloads")).unwrap_or_else(|| self.root.clone())
  }

  /// Saves one picture of the design, as it was taken in, where the user says.
  pub(super) fn save_image(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
    let Some(url) = self.document.as_ref().and_then(|document| document.assets.get(&name).cloned()) else { return };
    let picked = cx.prompt_for_new_path(&self.downloads(), Some(&name));
    cx.spawn_in(window, async move |this, cx| {
      let Ok(Ok(Some(to))) = picked.await else { return };
      let shown = to.display().to_string();
      let done = cx
        .background_executor()
        .spawn(async move {
          let (_, bytes) = ws_design::assets::decode(&url).ok_or_else(|| tr("designImageDamaged").to_string())?;
          std::fs::write(to, bytes).map_err(|error| error.to_string())
        })
        .await;
      let _ = this.update_in(cx, |_, window, cx| match done {
        Ok(()) => window.push_notification(Notification::info(trf("designSavedPicture", &[&shown])), cx),
        Err(error) => window.push_notification(crate::failure(error), cx),
      });
    })
    .detach();
  }
}
