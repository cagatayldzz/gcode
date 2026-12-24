//! The versions of a conflicted file side by side: the common ancestor, both branches and the working file, with how many
//! conflicts the working file still has.

use crate::strings::{tr, trf};
use crate::theme::FONT_SIZE_SM;
use gpui_kit::{
  component::{h_flex, label::Label, v_flex, ActiveTheme as _},
  *,
};
use std::{path::Path, rc::Rc};
use ws_git::ConflictVersions;

/// The lines of one pane.
type Lines = Rc<Vec<SharedString>>;

/// The four panes of one conflicted file.
pub(crate) struct MergeCompare {
  panes: [(SharedString, Lines); 4],
}

/// The lines of a version, or why there are none.
fn lines(text: Option<&str>, binary: bool) -> Lines {
  Rc::new(match text {
    Some(text) => text.lines().map(|line| line.to_owned().into()).collect(),
    None if binary => vec![tr("mergeCompareBinaryFileChooseOneSideWhole").into()],
    None => vec![tr("mergeCompareThisSideHasNoSuchFile").into()],
  })
}

impl MergeCompare {
  /// Read the three versions from the index and the result from the working tree.
  pub(crate) fn load(root: &Path, file: &str, current: &str, incoming: &str) -> Result<Self, String> {
    let ConflictVersions { base, ours, theirs, binary, .. } = ws_git::conflict_versions(root, file)?;
    let result = ws_git::workdir_file(root, Path::new(file)).and_then(|path| std::fs::read_to_string(path).ok());
    let left = result.as_deref().map_or(0, ws_git::unresolved_conflicts);
    let result_title = match left {
      0 => tr("mergeCompareResultNoConflictMarkers").to_owned(),
      1 => tr("mergeCompareResult1UnresolvedConflict").to_owned(),
      count => trf("mergeCompareResultCountUnresolvedConflicts", &[&count]),
    };
    Ok(Self {
      panes: [
        (tr("mergeCompareBase").into(), lines(base.as_deref(), binary)),
        (trf("mergeCompareOursCurrent", &[&current]).into(), lines(ours.as_deref(), binary)),
        (trf("mergeCompareTheirsIncoming", &[&incoming]).into(), lines(theirs.as_deref(), binary)),
        (result_title.into(), lines(result.as_deref(), binary)),
      ],
    })
  }
}

impl Render for MergeCompare {
  /// A two by two grid of panes; only the lines in view are built.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let border = cx.theme().border;
    let pane = |index: usize| {
      let (title, lines) = self.panes[index].clone();
      let list = uniform_list(("compare-lines", index), lines.len(), move |range, _, _| {
        range.map(|line| div().px_2().whitespace_nowrap().child(lines[line].clone())).collect()
      });
      v_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .border_1()
        .border_color(border)
        .rounded_md()
        .child(div().px_2().py_1().child(Label::new(title).font_weight(FontWeight::SEMIBOLD)))
        .child(div().flex_1().min_h_0().child(list.size_full()))
    };
    v_flex()
      .gap_2()
      .h(px(520.))
      .font_family(cx.theme().mono_font_family.clone())
      .text_size(FONT_SIZE_SM)
      .child(h_flex().flex_1().min_h_0().gap_2().child(pane(0)).child(pane(1)))
      .child(h_flex().flex_1().min_h_0().gap_2().child(pane(2)).child(pane(3)))
  }
}
