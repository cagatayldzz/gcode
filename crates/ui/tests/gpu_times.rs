//! The figures the frame profile takes from an exported Metal System Trace.

#![cfg(all(feature = "frame-profile", unix))]

use ws_ui::frame_profile::gpu_times::report;

/// A trace that was started one second before the measured window.
const CONTENTS: &str = "<trace-toc><run><info><summary><start-date>1970-01-01T03:00:09+03:00</start-date></summary></info></run></trace-toc>";

/// The summary of a run whose window began ten seconds after the Unix epoch.
const SUMMARY: &str = "window began (Unix seconds): 10.000\n";

/// Overlapping intervals are counted once, references are followed, and other processes and earlier rows are left out.
#[test]
fn counts_only_the_profiled_process_inside_the_window() {
  let intervals = r#"<result><node>
    <schema><col><mnemonic>start</mnemonic></col><col><mnemonic>duration</mnemonic></col><col><mnemonic>start-latency</mnemonic></col>
      <col><mnemonic>gpu-submission-id</mnemonic></col><col><mnemonic>process</mnemonic></col></schema>
    <row><t>1000000000</t><d>2000000</d><l>500000</l><s id="1">7</s><p id="2" fmt="app (42)"/></row>
    <row><t>1001000000</t><d>3000000</d><l>100000</l><s ref="1"/><p ref="2"/></row>
    <row><t>500000000</t><d>9000000</d><l>1</l><s>8</s><p ref="2"/></row>
    <row><t>1000000000</t><d>9000000</d><l>1</l><s>9</s><p fmt="other (421)"/></row>
  </node></result>"#;
  let surfaces = r#"<result><node>
    <schema><col><mnemonic>start</mnemonic></col><col><mnemonic>duration</mnemonic></col><col><mnemonic>event-label</mnemonic></col></schema>
    <row><t>1000000000</t><d>8000000</d><e fmt="surface of app (42)"/></row>
  </node></result>"#;

  let figures = report("42", CONTENTS, SUMMARY, 20.0, intervals, surfaces).unwrap();

  assert_eq!(
    figures,
    "GPU execution per submission ms: p50 4.00, p95 4.00, p99 4.00, max 4.00 (1 samples)\n\
     CPU to GPU start ms: p50 0.50, p95 0.50, p99 0.50, max 0.50 (1 samples)\n\
     surface on screen ms: p50 8.00, p95 8.00, p99 8.00, max 8.00 (1 samples)"
  );
}

/// A table without rows is reported as such, and a summary without a window is an error.
#[test]
fn reports_missing_samples_and_a_missing_window() {
  let empty = "<result/>";

  let figures = report("42", CONTENTS, SUMMARY, 20.0, empty, empty).unwrap();

  assert_eq!(figures.lines().filter(|line| line.ends_with("no samples")).count(), 3);
  assert!(report("42", CONTENTS, "", 20.0, empty, empty).is_err());
}
