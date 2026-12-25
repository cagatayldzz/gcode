# Conversations

Starting, writing and reading a conversation. Part of the [window layout](../window-layout.md).

**New conversation** (`workspace/composer.rs`, `composer_places.rs`). Takes the main area: the question, with the project's name as
the menu that changes it (or opens or clones another), over a message box with attached files as `@` mentions. The model button of
the box opens the card of `model_card.rs`: a rail with the starred models and the assistants (`assets/assistants.json`, less the
ones the project switched off), a searchable list of models (⌘1–⌘9) as the installed programs report them (`model_discovery.rs`, further ones behind *Show more*), the reasoning levels and the permissions. Under the box: the
branch the project has checked out and the permissions again. A conversation works in the project's folder.

**Drafts** (`workspace/drafts.rs`, `ws-conversation`'s `draft.rs`). As soon as something is written in the window of a new conversation, it
stands in the thread column, named by its first line and marked *Draft*. A click goes on
writing it, with its pictures, project, model, permissions and account. It stays, also over a restart, until it is sent (the
conversation takes its place), emptied, or deleted from its menu. A new thread always starts empty, so several drafts can wait.

**Conversation** (`chat.rs`, `workspace/chats.rs`, the `ws-conversation` crate). An assistant that talks in JSON lines is shown as a
conversation in the main area: messages, the time it worked with the tools it used (folded until clicked), requests to allow a tool, a stop button, the
context in use and the account's usage. It starts only in a trusted project, with the same environment as other assistant processes.
Each is saved as `conversations/<id>.json` in the data directory, listed under its project and in Activity, and goes on with the
assistant's own session. An assistant without that protocol runs in a terminal and its command is typed there.
A message of the user has copy and edit (back into the box); an answer has copy and ask again. While the assistant works, pulsing dots stand beside the
title. A conversation opens on its newest message and stays at the end while it grows, until the reader scrolls back (`chat/follow.rs`).
The header shows the status, the project and the title, over the
whole width. The git steps of the work are in the thread details, under the branch (`chat/git_actions.rs`). Text selected in an answer offers **Cite**, with an optional comment; the quotes
wait above the message box and are sent before the text (`chat/selection.rs`, `chat/cite.rs`). A summary of the assistant's thinking shows where it happened, folded once finished. A thread's right-click menu copies its id;
a message that names that id takes the other conversation's transcript along (`ws-conversation`, `reference.rs`). With two or more messages, short lines at the right edge stand for them: hovering shows the message and a click scrolls to it. The message
box is the one of the new conversation (`message_box.rs`): it grows with its text up to eight lines, then scrolls. A paste longer than that shows as a mark such as
`[Pasted text #1 +561 lines]` (`pasted.rs`), so the box never lays all of it out; sending puts the text back, and a draft keeps it.

**Changes button** (`chat/header.rs`). At the right end of the header, in a repository: it opens the diff and shows the lines the
conversation's work added and removed, counted while the conversation is on screen.

**Summary of a conversation** (`chat/summary.rs`). *Toggle thread details*, beside the drawer and panel switches (in the header when the
conversation is in the drawer), opens a panel beside the transcript. Open or closed is one saved choice for all conversations of a
profile (`thread_details` in the preferences). The panel holds the project's actions, the assistant and
its model, one-line meters for the context and the account's 5-hour and weekly limits, the project's branch, the git row, the files the
assistant wrote and the files attached with `@` (pictures as thumbnails that open large). The panel scrolls
as a whole when it is taller than the conversation, so it never runs over the terminal below.

The git row names the next approval (**Commit & push**, **Open pull request** or **Merge pull request**) and is greyed out while
nothing waits. The arrow beside it opens **Git actions**: Commit (to the conversation's branch, nothing is sent), Pull, Commit &
push, Create pull request and Create Branch. A pull request that conflicts with its base adds a **Fix conflicts** row above it.

**Chat parity.** The conversation view is a face on the assistant program: its commands come from the program itself, its
questions and plans are answered in the transcript, and messages written while it works are queued. A turn that prints
nothing for five minutes shows a card naming its running step, with *Keep waiting* and *Stop and continue*; a notification
says so too, also as a system notification (macOS) while the window is in the background.

**Surface picker** (`components::surface_picker`). An empty second pane, the pane beside a conversation and the drawer under it
show what can be opened in them as a row of small tiles. The pane beside a conversation is tall, so there they are a column
(`components::surface_column`).

**Conversation.** The header is one path: the project and the title. A new conversation is named by its first line until Claude
Code has written a short title (`workspace/chat_titles.rs`). Each turn has a line over its work, "Working for…" and then "Worked
for…", which folds what happened on the way; the last reply stays under it. Tools used one after the other are one group.
A finished turn that
changed files ends with a card of them and their line counts, whether a writing tool or a command changed them; a row opens the
file's diff in the panel at the right, or the file itself once it has no changes left.
While a turn runs, only its latest six steps show; a line over them says how many came before and unfolds them.

**Permission requests.** "Always allow" lets that tool run without asking for the rest of the conversation; the choice is saved
with the conversation. A conversation's id is a UUID, which "Copy > Thread ID" hands out.

**New conversation.** A row under the title band names the project and "New thread". The window has the same terminal drawer and
right panel switches as a conversation. Asking for a new thread also switches the
project to its main branch (`switch_to_main` in `workspace/branches.rs`): uncommitted changes are asked about first, and the branch
stays while another conversation works in the same repository.

**Refresh buttons** (`components::SpinButton`). Every refresh uses `components::REFRESH_ICON`, which turns once when clicked.

**Conversation view** (`chat.rs` and `chat/`): `process`, `turns`, `requests`, `composer`, `header`, `session`.

**Messages and attachments** (`attachment_view.rs`). Everything dropped, chosen or captured (pictures, videos, files and
folders) waits as a numbered tile, and its `[Image #N]`, `[Video #N]`, `[File #N]` or `[Folder #N]` mark is typed at the cursor
(`attachment_marks.rs`). The marks are underlined inline tokens in the box and underlined text in a sent message; resting on one
shows a small preview, in a message box only after a short wait. A click on a picture (a tile, a source, a file named in the summary or in an answer, or a tile of a new
conversation) shows it over the whole window in a box of 80% of the window's width and height (`workspace/image_preview.rs`);
Escape, the cross or a click puts it away. A video's still picture is made by Quick Look on macOS; elsewhere it shows its icon. A sent message lists
what is attached as `@path` mentions in its last paragraph, in the order of the marks. Every message and answer can be replied to. The last message can be taken back (*Undo send*)
until a tool runs for it: the assistant's process is ended and the message returns to the box. A session with earlier messages is
told with the next one that the message was withdrawn.
