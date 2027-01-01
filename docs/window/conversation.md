# Conversations

Starting, writing and reading a conversation. Part of the [window layout](../window-layout.md).

**New conversation** (`workspace/composer.rs`, `composer_places.rs`). Takes the main area: the question, with the project's name as
the menu that changes it (or opens or clones another), over a message box with attached files as `@` mentions. The model button of
the box opens the card of `model_card.rs`: a search with switches for the starred models and the assistants (`assets/assistants.json`,
less the ones the project switched off), a list of models (⌘1–⌘9) as the installed programs report them (`model_discovery.rs`, further ones behind *Show more*) and under it the reasoning levels. The permissions are a button of their own. Under the box: the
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
whole width, with the Git steps of the work (`chat/git_actions.rs`) and the project's actions at its right. Text selected in an answer offers **Cite**, with an optional comment; the quotes
wait above the message box and are sent before the text (`chat/selection.rs`, `chat/cite.rs`). A summary of the assistant's thinking shows where it happened, folded once finished. A thread's right-click menu copies its id;
a message that names that id takes the other conversation's transcript along (`ws-conversation`, `reference.rs`). With two or more messages, short lines at the right edge stand for them: hovering shows the message and a click scrolls to it. The message
box is the one of the new conversation (`message_box.rs`): it grows with its text up to eight lines, then scrolls. A paste longer than that shows as a mark such as
`[Pasted text #1 +561 lines]` (`pasted.rs`), so the box never lays all of it out; sending puts the text back, and a draft keeps it.
A paste of more than 20,000 characters is not sent as text: it is written to `attachments/` and the message names the file, with
its number of lines and first lines, so the assistant searches it instead of reading all of it again with every step.

**Changes button** (`chat/header.rs`). In the title band, left of the drawer and panel switches, in a repository: it opens the diff and shows the lines the
conversation's work added and removed, counted while the conversation is on screen. The same numbers are on its row in the list. Only
its own lines count: what other conversations changed in the same files is left out, by applying the changes its turns recorded to the
current commit (`ws_git::part_line_counts`). Where its lines build on another's uncommitted ones, its turns' numbers are added up.

**Usage** (`workspace/status_footer.rs`). In the column of threads, in a row of its own right under the search field, with a tooltip naming each share: the account's
5-hour and weekly limits, with a refresh button; a click opens the limits and, one step further, the assistant's accounts to
choose, add or manage.

**Header actions** (`HeaderActions` in `workspace/status_footer.rs`). At the right of a conversation's header, in a quiet color: its
branch (a click renames it) and **Git**, whose menu opens under it with every git step (**Commit**, **Pull**, **Commit &
push**, **Push to branch…**, **Create pull request**, **Create Branch**, and **Merge pull request** once there is a request; a step
that cannot be taken is greyed out), with **Fix conflicts** before it while a pull request conflicts with its base; then the
project's local servers while there are any, and the project's actions as one **Action** button, with the last one run's icon, whose menu runs,
changes, deletes and adds them. The header of a new conversation holds the servers and actions; the row under the message box shows the project's branch.

**Message box** (`message_box.rs`, `model_card.rs`). At the left the plus button (files, a folder), the model button, which
opens one card with the models and the reasoning levels, and the permissions button; at the right the send button, which says *Send*
once something is written. Under the box: the folder when it is not the project's, its branch and, in a conversation, a ring for the context.
The model card of a conversation lists every assistant that can hold one, also while a turn runs: what is picked then starts with
the next message. A model of another assistant makes it the app's choice; the next session is told what was said and done so far
(`Conversation::hand_to`), so it can go on with unfinished work.

**Changes in the panel** (`side_diff.rs`). The branch, a message box (an empty one gets a generated message), *Commit & push N
files* (confirmed in a dialog; *Commit* alone is in its menu), a filter, and the changed files, each with a box that puts it in the
commit, its added and removed lines and the letter of its change. A click on a row opens the file's diff in a column at the right of
the list, with the steps through its changes and line wrapping.

**Chat parity.** The conversation view is a face on the assistant program: its commands come from the program itself, its
questions and plans are answered in the transcript, and messages written while it works are queued: they go one at a time from the top, each after the turn before it has ended. A turn that prints
nothing for five minutes shows a card naming its running step, with *Keep waiting* and *Stop and continue*; a notification
says so too, also as a system notification (from an app bundle on macOS; clicking it opens the conversation) while the window is in the background.

**Surface picker** (`components::surface_picker`). An empty second pane, the pane beside a conversation and the drawer under it
show what can be opened in them as a row of small tiles. The pane beside a conversation is tall, so there they are a column
(`components::surface_column`).

**What goes with a message.** Everything added to the user's words is put together in one place (`ws_conversation`, `outgoing.rs`):
the history for a session that has not heard it, what joined threads asked and changed, short remarks of the app and the transcripts
of threads named by their id. The user's words are never cut. Referenced threads share a budget, keep their beginning and their end
and say what is left out; one the session already has is not sent again until it changes, the session is new or its context shrank.
A message that would bring more than 30,000 characters of them asks first while it is still in its box. Under each message a line
says what was added and about how many tokens that is, and the activity log records sizes only.

**Conversation.** The header is one path: the project and the title. A new conversation is named by its first line. With
**Name threads with the assistant** on in Settings → Conversations (off by default, since it is a model request of its own), the
assistant writes a short title that replaces it (`workspace/chat_titles.rs`). A thread that still goes by its first line also offers
**Name with assistant** in its menu, which makes that one request when chosen. Neither applies to a thread started about an issue or a
pull request, to an automation's run or to an assistant that cannot answer a single question (only Claude can). Stopping a turn or deleting
the thread ends a request under way. Each turn has a line over its work, the assistant's logo and
"*model* working for…" and then "*model* worked for…", which folds what happened on the way; the last reply stays under it. The steps hang
from that line, each with a tile that turns into an arrow under the pointer; the running one shows what it was asked under it. The calls
of the group a turn is at are listed as they come, each with what it is for and marks of the files and program it touches. Tools used one after the other are one group.
The changed files are not listed in
the transcript; the changes button of the title band opens them in the panel at the right.
While a turn runs, only its latest six steps show; a line over them says how many came before and unfolds them.

**Permission requests.** "Always allow" lets that tool run without asking for the rest of the conversation; the choice is saved
with the conversation. A conversation's id is a UUID, which "Copy > Thread ID" hands out.

**New conversation.** A row under the title band names the project and "New thread". The window has the same terminal drawer and
right panel switches as a conversation. Asking for a new thread also switches the
project to its main branch (`switch_to_main` in `workspace/branches.rs`): uncommitted changes are asked about first, and the branch
stays while another conversation works in the same repository. The branch under the message box opens the branch menu
(`workspace/render_menus.rs`) to pick another one.

**Conversations an assistant opens** (`workspace/thread_tools.rs`). With **Give assistants the app's tools** turned on in Settings (off by
default, see [cost parity](../cost-parity.md)), the app gives an assistant the built-in browser and the tool server
`app_threads` (the executable with `--thread-tools`, over the same socket): `start_thread` opens a conversation and sends it its first
message, `list_threads` and `read_thread` show how far those it opened are and what they answered. A new one is listed like any
other and does not take the screen. It works in the same folder with the same assistant, model, permission mode and account, and tools
always allowed there are asked about again. `start_thread` can name another project the app lists (by name or folder); it then works
in that project's folder, and is refused when the user has not yet agreed to start an assistant there. To keep a mistaken loop from using up the
account, one opened this way (`started_by` in its file) gets no such tools itself, and at most five of one conversation's work at once.

**Tokens** (`chat/spending.rs`). The button under the box opens what the thread used turn by turn; a line over the box says what
the next message carries besides the words written. Token limits and their dialog are described in
[cost parity](../cost-parity.md). **App tools in this thread** in a thread's menu overrides the setting for that thread, from its
assistant's next start.

**Refresh buttons** (`components::SpinButton`). Every refresh uses `components::REFRESH_ICON`, which turns once when clicked.

**Conversation view** (`chat.rs` and `chat/`): `process`, `turns`, `requests`, `composer`, `header`, `session`.

**Sending** (`chat/process.rs`). A message shows in the transcript at once, and nothing that can be slow runs on the interface
thread on its way to the assistant. Conversations it names are read in the background (also to measure them before a large
addition is asked about), the assistant's process is started in the background, and every line to it, through a pipe or a relay's
file, is written in order by a thread of its own, with a bound on what may wait. The message leaves only once it is put together,
the checkpoint is taken and the program is ready; a stop before that gives it up. Until the assistant shows that it has it, the
line over the turn says that it is being prepared or was sent. The activity log notes how long each of these steps took.

**Messages and attachments** (`attachment_view.rs`). Everything dropped, chosen or captured (pictures, videos, files and
folders) waits as a numbered tile, and its `[Image #N]`, `[Video #N]`, `[File #N]` or `[Folder #N]` mark is typed at the cursor
(`attachment_marks.rs`). The marks are underlined inline tokens in the box and underlined text in a sent message; resting on one
shows a small preview, in a message box only after a short wait. A click on a picture (a tile, a source, a file named in the summary or in an answer, or a tile of a new
conversation) shows it large in a Kit `Dialog` (`workspace/image_preview.rs`);
Escape, the cross or a click beside the dialog puts it away. A video plays in a box of 80% of the window's width and height
(`workspace/video_preview.rs`) with the system's own playback controls; only the full screen button above it or F
makes it fill the window. A video's still picture is made by Quick Look on macOS; elsewhere it shows its icon. A sent message lists
what is attached as `@path` mentions in its last paragraph, in the order of the marks. Every message and answer can be replied to. The last message can be taken back (*Undo send*)
until a tool runs for it: the assistant's process is ended and the message returns to the box. A session with earlier messages is
told with the next one that the message was withdrawn.

**Outline** (`chat/outline.rs`). Down the left side of the messages stands a short line for each message of the user, once there are two;
those in sight are brighter. The lines near the pointer widen like a wave, a card says what that message asked and how it was answered,
and a click scrolls to it. A long conversation shows the ten lines around what is being read;
while the pointer rests on one of the three at the top or the bottom, they move on that way, faster the nearer the end. It needs room beside the messages: it fades out when the view gets narrow and back in when it is wide again.
