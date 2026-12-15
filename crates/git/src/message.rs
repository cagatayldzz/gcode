//! The rules a commit subject can be asked to follow.

/// The types the Conventional Commits convention and its common extensions use.
const TYPES: [&str; 11] = ["feat", "fix", "build", "chore", "ci", "docs", "perf", "refactor", "revert", "style", "test"];

/// Checks a subject line against Conventional Commits: `type(scope)!: description`. The error says what to change.
///
/// Subjects Git writes itself (merges, reverts, fixups) pass, since the user did not phrase them.
pub fn check_conventional(subject: &str) -> Result<(), String> {
  if ["Merge ", "Revert \"", "fixup! ", "squash! ", "amend! "].iter().any(|start| subject.starts_with(start)) {
    return Ok(());
  }
  let shape = "Write the subject as type(scope): description, for example \"fix(editor): keep the cursor\".";
  let (head, description) = subject.split_once(": ").ok_or(shape)?;
  let head = head.strip_suffix('!').unwrap_or(head);
  let (kind, scope) = match head.split_once('(') {
    Some((kind, rest)) => (kind, Some(rest.strip_suffix(')').ok_or(shape)?)),
    None => (head, None),
  };
  if !TYPES.contains(&kind) {
    return Err(format!("\"{kind}\" is not a Conventional Commits type. Use one of: {}.", TYPES.join(", ")));
  }
  if scope.is_some_and(|scope| scope.trim().is_empty() || scope.contains(['(', ')'])) || description.trim().is_empty() {
    return Err(shape.into());
  }
  Ok(())
}
