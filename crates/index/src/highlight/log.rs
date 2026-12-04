//! Classifies common timestamps, severities and values in application logs.

use regex::Regex;
use std::sync::LazyLock;

use super::{Builder, Role};

/// Match whole tokens in display order, with timestamps and quoted strings before their contents.
static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
  Regex::new(concat!(
    r#"(?P<comment>\b[0-9]{4}-[0-9]{2}-[0-9]{2}(?:T[0-9:.]+(?:Z|[+-][0-9:]+)?)?|\b[0-9]{1,2}:[0-9]{2}(?::[0-9]{2}(?:[.,][0-9]+)?)?(?:Z|[+-][0-9:]+)?\b|\b(?:TRACE|Trace|trace)\b:?)"#,
    r#"|(?P<warning>\[(?i:warning|warn|wrn|wn|w)\]|\b(?:WARNING|WARN|Warn|WW)\b|\b(?i:warning):)"#,
    r#"|(?P<error>\[(?i:error|err|er|e|fatal|ftl|f)\]|\b(?:ALERT|CRITICAL|EMERGENCY|ERROR|FAILURE|FAIL|Fatal|FATAL|Error|EE)\b|\b(?i:error):)"#,
    r#"|(?P<value>^[\t ]*at[\t ].*|"[^"]*"|'[^']*'|\b[A-Za-z.]*Exception\b)"#,
    r#"|(?P<constant>\[(?i:debug|dbug|dbg|de|d)\]|\b(?:DEBUG|Debug)\b|\b(?i:debug):|\b[a-z]+://\S+\b/?|"#,
    r#"\b[0-9a-fA-F]{8}(?:-?[0-9a-fA-F]{4}){3}-?[0-9a-fA-F]{12}\b|\b(?:0x[0-9a-fA-F]+|[0-9]+|true|false|null)\b|"#,
    r#"\b(?:[0-9a-fA-F]{40}|[0-9a-fA-F]{10}|[0-9a-fA-F]{7})\b|\b(?:[\w-]+\.)+[\w-]+\b)"#,
  ))
  .expect("valid log token expression")
});

/// Append log styles while preserving byte coverage and leaving ordinary message text in the foreground.
pub(super) fn highlight_line(line: &str, offset: usize, builder: &mut Builder) {
  for captures in TOKENS.captures_iter(line) {
    // The expression uses disjoint named alternatives, so the first set group determines the role.
    let Some((span, role)) =
      [("comment", Role::Comment), ("warning", Role::Name), ("error", Role::Error), ("value", Role::Value), ("constant", Role::Constant)]
        .into_iter()
        .find_map(|(name, role)| captures.name(name).map(|span| (span, role)))
    else {
      continue;
    };
    builder.push(offset + span.start()..offset + span.end(), role);
  }
}
