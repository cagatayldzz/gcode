//! What a search of the thread list reads of a conversation.

use std::path::PathBuf;
use ws_conversation::{Conversation, Item};

#[test]
fn search_text_has_messages_answers_and_tool_subjects_but_no_thoughts_or_output() {
  let mut conversation = Conversation::new(PathBuf::from("/project"), PathBuf::from("/project"), "claude");
  conversation.items.push(Item::User { text: "Fix the Voucher page".into(), at: 1 });
  conversation.items.push(Item::Thought { text: "pondering".into() });
  let tool =
    Item::Tool { id: "1".into(), name: "Read".into(), summary: "src/Accounting-Voucher.tsx".into(), output: Some("secret".into()), failed: false };
  conversation.items.push(tool);
  conversation.items.push(Item::Reply { text: "The Total was wrong".into(), at: 2 });

  let text = conversation.search_text();

  assert_eq!(text, "fix the voucher page\nsrc/accounting-voucher.tsx\nthe total was wrong\n");
}
