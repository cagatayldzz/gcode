//! Saves a local file through the system's save dialog.

use crate::strings::trf;
use gpui_kit::{component::WindowExt as _, App, Window};
use std::{
  fs, io,
  path::{Path, PathBuf},
};

/// Lets the user choose where to keep a copy, starting in Downloads. `failed` names the error message for this file type.
pub(crate) fn save_copy(path: PathBuf, failed: &'static str, window: &mut Window, cx: &mut App) {
  let folder = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Downloads")).unwrap_or_else(std::env::temp_dir);
  let name = crate::attachment_view::display_name(&path);
  window
    .spawn(cx, async move |cx| {
      // Links can outlive temporary files. Check before showing a save dialog, off the interface thread.
      let result = cx
        .background_executor()
        .spawn(async move {
          let details = path.metadata()?;
          if !details.is_file() {
            return Err(io::ErrorKind::InvalidInput.into());
          }
          Ok::<_, io::Error>(path)
        })
        .await;
      let result = async {
        let path = result?;
        let chosen = cx.update(|_, cx| cx.prompt_for_new_path(&folder, Some(&name)))?;
        // Closing the dialog without choosing a path leaves the source alone.
        if let Some(target) = chosen.await?? {
          cx.background_executor().spawn(async move { copy_file(&path, &target) }).await?;
        }
        Ok::<_, anyhow::Error>(())
      }
      .await;
      if let Err(error) = result {
        let _ = cx.update(|window, cx| window.push_notification(crate::failure(trf(failed, &[&error])), cx));
      }
    })
    .detach();
}

/// Copies the source beside the destination first so failed writes leave the destination intact.
fn copy_file(source: &Path, target: &Path) -> io::Result<()> {
  // Selecting the source itself is a no-op, including when it is named through a symlink.
  let source = source.canonicalize()?;
  if target.canonicalize().is_ok_and(|target| target == source) {
    return Ok(());
  }
  let folder = target.parent().ok_or(io::ErrorKind::InvalidInput)?;
  let mut copy = tempfile::NamedTempFile::new_in(folder)?;
  // Keep the new file private during the copy and stream it so large artifacts fit in memory.
  io::copy(&mut fs::File::open(source)?, &mut copy)?;
  copy.persist(target)?;
  Ok(())
}
