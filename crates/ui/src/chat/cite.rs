//! Quoting a passage of an answer: how a message carries its quotes, and how a sent message is read back into them.

/// A passage picked from an answer, with what the user says about it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cite {
  pub quote: String,
  pub comment: String,
}

/// A stretch of a sent message: quoted lines, or the user's own words.
#[derive(Debug, PartialEq)]
pub(crate) enum Part {
  Quote(String),
  Words(String),
}

/// The message as the assistant gets it: each quote with its comment under it, then what was typed.
pub(crate) fn compose(cites: &[Cite], message: &str) -> String {
  let quoted = cites.iter().map(|cite| {
    let quote = cite.quote.lines().map(|line| format!("> {line}")).collect::<Vec<_>>().join("\n");
    // The blank line keeps the comment from being read as part of the quote.
    if cite.comment.is_empty() {
      quote
    } else {
      format!("{quote}\n\n{}", cite.comment)
    }
  });
  quoted.chain((!message.is_empty()).then(|| message.to_string())).collect::<Vec<_>>().join("\n\n")
}

/// Splits a sent message into its quotes and the words between them, in order.
pub(crate) fn parts(text: &str) -> Vec<Part> {
  let mut found: Vec<Part> = Vec::new();
  for line in text.lines() {
    match (line.strip_prefix('>'), found.last_mut()) {
      (Some(quoted), Some(Part::Quote(quote))) => {
        quote.push('\n');
        quote.push_str(quoted.trim_start());
      }
      (Some(quoted), _) => found.push(Part::Quote(quoted.trim_start().to_string())),
      (None, Some(Part::Words(words))) => {
        words.push('\n');
        words.push_str(line);
      }
      // A blank line after a quote only separates it.
      (None, _) if line.trim().is_empty() => {}
      (None, _) => found.push(Part::Words(line.to_string())),
    }
  }
  for part in &mut found {
    if let Part::Words(words) = part {
      words.truncate(words.trim_end().len());
    }
  }
  found
}
