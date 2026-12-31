//! The words for why a search, a replacement or a file change could not be done. The engines know nothing of the interface, so
//! the desktop views and the phone's requests word their errors here.

use crate::strings::tr;
use ws_index::search::{ApplyError, SearchError};

/// Why a search or a replacement preview failed.
pub(crate) fn search(error: SearchError) -> String {
  match error {
    SearchError::NotAFolder => tr("projectSearchProjectFolder").to_string(),
    SearchError::Pattern(reason) => reason,
    SearchError::TooLarge => tr("projectSearchReplacementToo").to_string(),
    // A stopped plan is never shown; the job board reads this word as a stop rather than a failure.
    SearchError::Cancelled => ws_process::CANCELLED.to_string(),
  }
}

/// Why a reviewed replacement was not written.
pub(crate) fn apply(error: ApplyError) -> String {
  match error {
    ApplyError::Changed => tr("projectSearchFileChanged").to_string(),
    ApplyError::Disk(error) => error.to_string(),
  }
}
