//! Which files of a reply are offered for download.

use std::path::Path;
use ws_ui::reply_files::mentioned;

/// Paths in inline code and in links are found once, relative ones from the conversation's folder.
#[test]
fn finds_deliverables_in_code_and_links() {
  let folder = Path::new("/work");
  let text = "- **UHD:** `/out/promo uhd.mp4`\n- [Sheet](<dist/Totals (1).xlsx>) and [again](dist/Totals%20(1).xlsx)\n`/out/promo uhd.mp4`";
  assert_eq!(mentioned(text, folder), [Path::new("/out/promo uhd.mp4"), Path::new("/work/dist/Totals (1).xlsx")]);
}

/// Sources, folders, web addresses, scripts and code blocks are not handed over.
#[test]
fn leaves_out_what_is_only_talked_about() {
  let text = "See `docs/designs.html`, `dist/` and `run.sh`.\n[site](https://example.com/a.mp4)\n```sh\nopen `a.mp4`\n```";
  assert!(mentioned(text, Path::new("/work")).is_empty());
}
