//! A paired client is answered over TLS; one without the secret is not.

// A client of the server, shared with the preview tests.
#[path = "support/client.rs"]
mod client;

use client::Client;
use serde_json::{json, Value};
use std::sync::{
  atomic::{AtomicUsize, Ordering},
  Arc, Mutex,
};
use ws_remote::{pairing_link, Identity, Method, Server, Signal, CAPABILITIES};

/// The handshakes of old and new peers, which the mobile app's tests read too.
const HANDSHAKES: &str = include_str!("fixtures/handshake.json");

/// Conversations and the change between them, which the mobile app's tests read too.
const WIRE: &str = include_str!("fixtures/wire.json");

/// Starts a server on a free port that answers an overview with one value and refuses everything else.
fn server(identity: &Identity) -> Server {
  Server::start(identity, "Test".into(), |call| {
    let answer = match call.method {
      Method::Overview => Ok(json!({ "threads": [] })),
      _ => Err("No.".to_string()),
    };
    let _ = call.reply.send(answer);
  })
  .unwrap()
}

/// The paired client is served, and an answer it already has is not sent again.
#[test]
fn serves_a_paired_client() {
  let identity = Identity::generate(0).unwrap();
  let server = server(&identity);
  let mut client = Client::connect(server.port());
  let hello = client.ask(json!({ "id": 1, "method": "hello", "token": identity.token }));
  assert_eq!(hello["ok"]["name"], "Test");
  let first = client.ask(json!({ "id": 2, "method": "overview" }));
  assert_eq!(first["ok"]["threads"], json!([]));
  let again = client.ask(json!({ "id": 3, "method": "overview", "known": first["revision"] }));
  assert_eq!(again, json!({ "id": 3, "unchanged": true }));
  assert_eq!(client.ask(json!({ "id": 4, "method": "stop", "thread": "a" }))["error"], "No.");
  assert!(client.ask(json!({ "id": 5, "method": "shell" }))["error"].is_string());
}

/// Every phone of the shared fixtures is served or turned away as written there, and one turned away reaches nothing.
#[test]
fn answers_old_and_new_phones() {
  let identity = Identity::generate(0).unwrap();
  let server = server(&identity);
  let fixtures: Value = serde_json::from_str(HANDSHAKES).unwrap();
  let current = &fixtures["hosts"][0]["answer"];
  for phone in fixtures["phones"].as_array().unwrap() {
    let case = &phone["case"];
    let mut hello = phone["hello"].clone();
    hello["token"] = json!(identity.token);
    let mut client = Client::connect(server.port());
    let mut answer = client.ask(hello);
    if phone["accepted"] == true {
      // Differs with every run of a server.
      let ledger = answer["ok"].as_object_mut().unwrap().remove("ledger");
      assert!(ledger.is_some_and(|ledger| ledger.is_string()), "{case}");
      // The answer is the one the mobile app is tested to read.
      assert_eq!(&answer, current, "{case}");
    } else {
      assert_eq!(answer["code"], "incompatible", "{case}");
      assert!(client.line().is_empty(), "{case}");
    }
  }
}

/// Every listed capability is a method the computer reads, so that nothing is offered that would not be understood.
#[test]
fn lists_only_known_methods() {
  let mut fields = json!({ "thread": "a", "text": "b", "project": "c", "request": "d", "decision": "allow", "answers": [], "path": "e", "terminal": "f", "days": 7, "port": 1, "image": "g", "number": 1, "title": "h", "source": "i", "target": "j", "head": "k", "verdict": "comment", "pages": 1, "run": 2, "job": 3,
    "attempt": 1, "device": "m", "action": "home", "max": 1, "quality": 1, "stroke": "up", "x": 1, "y": 1, "width": 1, "height": 1 });
  // Added apart, as one literal of this size is more than the macro expands.
  let draft = json!({ "name": "r", "prompt": "s", "project": "t", "agent": "u", "once": false, "every": "day", "time": "09:00", "weekday": 0, "zone": "Europe/London" });
  let later = json!({ "automation": "n", "enabled": true, "extension": "o", "note": "p", "revision": "q", "pinned": true });
  fields.as_object_mut().unwrap().extend(later.as_object().unwrap().clone());
  let managed = json!({ "favorite": true, "destination": "v", "url": "w", "task": "x", "name": "y", "command": "z" });
  fields.as_object_mut().unwrap().extend(managed.as_object().unwrap().clone());
  let found = json!({ "query": "a", "replacement": "b", "files": [], "change": { "kind": "delete", "path": "c" } });
  fields.as_object_mut().unwrap().extend(found.as_object().unwrap().clone());
  // Older pages name what the phone holds and where they end.
  let paged = json!({ "before": 1, "at": 1, "mark": "a", "limit": 1, "position": 1, "offset": 0 });
  fields.as_object_mut().unwrap().extend(paged.as_object().unwrap().clone());
  // An upload is named by the phone and sent in pieces.
  let uploaded = json!({ "upload": "a", "size": 1, "data": "b" });
  fields.as_object_mut().unwrap().extend(uploaded.as_object().unwrap().clone());
  // A queued message is named apart from the request's own `id`.
  fields["message"] = json!("a");
  for capability in CAPABILITIES {
    let mut request = fields.clone();
    request["method"] = json!(capability);
    // What a new terminal runs is told by `kind`, which for a change of files is inside `change`.
    if *capability == "open_shell" {
      request["kind"] = json!("shell");
    }
    // `draft` is a yes or no when opening a pull request and a whole form when saving an automation.
    if *capability == "save_automation" {
      request["draft"] = draft.clone();
    }
    // A language request has actions of its own and names the version of the file it is about; an edit is applied by its preview.
    if *capability == "language" {
      request["action"] = json!("diagnostics");
      request["version"] = json!("v");
    }
    // A save says how the file is written, and an earlier version is named by when it was replaced.
    if *capability == "save" {
      request["encoding"] = json!("utf-8");
      request["eol"] = json!("lf");
    }
    // Both lists page by a cursor of words.
    if *capability == "threads" || *capability == "tasks" {
      request["before"] = json!("1:a");
    }
    // The repository is asked about one thing at a time, named by its action.
    if *capability == "repository" {
      request["action"] = json!("branches");
    }
    // The work of a conversation is asked about one thing at a time, named by its action.
    if *capability == "work" {
      request["action"] = json!("review");
    }
    // So is where a conversation goes on.
    if *capability == "continuation" {
      request["action"] = json!("look");
    }
    // A browser tab is named with what is done with it, and a touch with the picture it was made on.
    if capability.starts_with("browser") {
      request["tab"] = json!("1");
      request["action"] = json!("select");
      request["max"] = json!(640);
      request["quality"] = json!(50);
      request["view"] = json!("v");
      request["kind"] = json!("key");
      request["key"] = json!("enter");
    }
    // Git changes name a side, what was reviewed and, for a task, its kind.
    if capability.starts_with("git_") {
      request["side"] = json!("staged");
      request["revision"] = json!("r");
      request["task"] = json!("t");
      request["kind"] = json!("fetch");
      request["remote"] = json!("origin");
    }
    // Issues are listed by state, and a change of one names its number, the words or whether it is to be open.
    if capability.contains("issue") {
      request["state"] = json!("open");
      request["seen"] = json!("s");
      request["open"] = json!(true);
    }
    // A registration for push names the phone, Apple's token and the pairing's tag; a tap names an event.
    if capability.starts_with("push_") {
      request["device"] = json!("d");
      request["token"] = json!("ab");
      request["environment"] = json!("sandbox");
      request["tag"] = json!("t");
      request["event"] = json!("e");
    }
    // A change of a tool server names what to do with which listed one, and the revision of the list.
    if *capability == "change_tool_server" {
      request["action"] = json!("remove");
      request["server"] = json!("s");
      request["revision"] = json!("r");
    }
    // A search by name names what is typed.
    if *capability == "find_files" {
      request["query"] = json!("a");
    }
    // A test is named by its project, file and line.
    if *capability == "project_tests" || *capability == "run_test" {
      request["project"] = json!("p");
    }
    if *capability == "run_test" {
      (request["file"], request["name"], request["line"]) = (json!("a.rs"), json!("a"), json!(0));
    }
    // The tools name what they are asked about.
    if *capability == "packages" {
      request["project"] = json!("p");
    }
    if *capability == "stop_command" {
      request["terminal"] = json!(1);
    }
    if *capability == "snippets" {
      request["language"] = json!("rust");
    }
    // The debugger is asked about one thing at a time, named by its action.
    if *capability == "debug" {
      request["project"] = json!("p");
      request["action"] = json!("look");
    }
    // The settings pages name what they are asked about.
    if *capability == "distrust" || *capability == "environment" {
      request["project"] = json!("p");
    }
    if ["environment", "secrets", "profiles"].contains(capability) {
      request["action"] = json!("list");
    }
    if *capability == "backup" {
      request["action"] = json!("check");
    }
    if *capability == "workspace_import" {
      request["text"] = json!("{}");
    }
    // Accounts, devices, designs and the player are asked about one thing at a time.
    if ["hosting_accounts", "agent_accounts", "spotify", "design"].contains(capability) {
      request["project"] = json!("p");
      request["action"] = json!(if *capability == "spotify" { "look" } else { "list" });
    }
    if *capability == "computer_terminal" {
      request["action"] = json!("look");
    }
    if *capability == "device_setup" {
      request["action"] = json!("options");
    }
    // A change of a setting names it and what it is to be.
    if *capability == "change_setting" {
      request["setting"] = json!("auto_save");
      request["value"] = json!(true);
    }
    request["saved"] = json!(1);
    request["plan"] = json!("p");
    assert!(serde_json::from_value::<Method>(request).is_ok(), "{capability}");
  }
}

/// A phone that closes the connection while a language server works is no longer waited for, and the work is told so.
#[test]
fn gives_up_language_work_when_the_phone_leaves() {
  let identity = Identity::generate(0).unwrap();
  let asked = Arc::new(Mutex::new(None));
  let kept = asked.clone();
  // The answer is never sent; the reply is kept so that the server goes on waiting.
  let server = Server::start(&identity, "Test".into(), move |call| *kept.lock().unwrap() = Some((call.cancel, call.reply))).unwrap();
  let mut client = Client::connect(server.port());
  client.ask(json!({ "id": 1, "method": "hello", "token": identity.token }));
  client.send(json!({ "id": 2, "method": "language", "project": "/p", "path": "a.ts", "version": "v", "action": "diagnostics" }));
  let cancel = loop {
    if let Some((cancel, _)) = asked.lock().unwrap().as_ref() {
      break cancel.clone();
    }
    std::thread::sleep(std::time::Duration::from_millis(10));
  };
  assert!(!cancel.is_set());
  drop(client);
  let started = std::time::Instant::now();
  while !cancel.is_set() {
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "the work was not given up");
    std::thread::sleep(std::time::Duration::from_millis(20));
  }
}

/// A wrong secret is refused and the connection ends.
#[test]
fn refuses_a_wrong_secret() {
  let identity = Identity::generate(0).unwrap();
  let server = server(&identity);
  let mut client = Client::connect(server.port());
  assert_eq!(client.ask(json!({ "id": 1, "method": "hello", "token": "guess" }))["code"], "unpaired");
  assert!(client.line().is_empty());
}

/// The saved identity is read back, is private, and a new secret changes the link but not the pinned certificate.
#[test]
fn keeps_the_identity() {
  let folder = tempfile::tempdir().unwrap();
  let path = folder.path().join("remote.json");
  let mut identity = Identity::load_or_create(&path, 7).unwrap();
  assert_eq!(Identity::load_or_create(&path, 9).unwrap().token, identity.token);
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
  }
  let (pin, link) = (identity.fingerprint(), pairing_link(&identity, &["host".into()]));
  identity.renew_token().unwrap();
  assert_eq!(identity.fingerprint(), pin);
  assert_ne!(pairing_link(&identity, &["host".into()]), link);
}

/// A computer with one conversation that the test changes.
#[derive(Clone)]
struct Conversation {
  detail: Arc<Mutex<Value>>,
  /// The signal of the latest watch.
  signal: Arc<Mutex<Option<Signal>>>,
  /// How often the conversation was read.
  reads: Arc<AtomicUsize>,
}

// Serving and changing it.
impl Conversation {
  /// A conversation with one message and the start of a reply.
  fn new() -> Self {
    let detail = json!({ "items": [{ "position": 0, "text": "hi" }], "earlier": 0, "writing": "Hel", "queued": [], "working": true });
    Self { detail: Arc::new(Mutex::new(detail)), signal: Arc::default(), reads: Arc::default() }
  }

  /// Starts a server that answers with the conversation.
  fn serve(&self, identity: &Identity) -> Server {
    let conversation = self.clone();
    Server::start(identity, "Test".into(), move |call| {
      conversation.reads.fetch_add(1, Ordering::SeqCst);
      if let Some(signal) = call.changes {
        *conversation.signal.lock().unwrap() = Some(signal);
      }
      let _ = call.reply.send(Ok(conversation.detail.lock().unwrap().clone()));
    })
    .unwrap()
  }

  /// Edits the conversation and tells the watching connection.
  fn change(&self, edit: impl FnOnce(&mut Value)) {
    edit(&mut self.detail.lock().unwrap());
    self.signal.lock().unwrap().as_ref().unwrap().raise();
  }
}

/// A paired client that watches the conversation, with the first answer.
fn watching(server: &Server, identity: &Identity, known: Value) -> (Client, Value) {
  let mut client = Client::connect(server.port());
  let hello = client.ask(json!({ "id": 1, "method": "hello", "token": identity.token, "version": 1 }));
  assert!(hello["ok"]["capabilities"].as_array().unwrap().contains(&json!("watch")));
  let first = client.ask(json!({ "id": 2, "method": "watch", "thread": "a", "known": known }));
  (client, first)
}

/// Only what differs is sent, in order, each change starting where the one before ended, and nothing is read while nothing is
/// signalled.
#[test]
fn sends_changes_to_a_watching_phone() {
  let identity = Identity::generate(0).unwrap();
  let conversation = Conversation::new();
  let server = conversation.serve(&identity);
  let (mut client, first) = watching(&server, &identity, Value::Null);
  assert_eq!(first["ok"]["writing"], "Hel");

  conversation.change(|detail| detail["writing"] = json!("Hello"));
  let grown = client.read()["change"].clone();
  assert_eq!(grown["from"], first["revision"]);
  assert_eq!(grown["writing"], json!({ "append": "lo" }));
  assert!(grown.get("items").is_none() && grown.get("queued").is_none());

  // The reply is finished: it becomes an entry, and a message waits for the next turn.
  conversation.change(|detail| {
    detail["writing"] = json!("");
    detail["items"].as_array_mut().unwrap().push(json!({ "position": 1, "text": "Hello" }));
    detail["queued"] = json!(["next"]);
  });
  let finished = client.read()["change"].clone();
  assert_eq!(finished["from"], grown["cursor"]);
  assert_eq!(finished["writing"], json!({ "set": "" }));
  assert_eq!(finished["items"], json!([{ "position": 1, "text": "Hello" }]));
  assert_eq!((&finished["earlier"], &finished["total"]), (&json!(0), &json!(2)));
  assert_eq!(finished["queued"], json!(["next"]));

  // An entry taken back is told by the number that remain.
  conversation.change(|detail| {
    detail["items"].as_array_mut().unwrap().pop();
  });
  let shorter = client.read()["change"].clone();
  assert_eq!((&shorter["items"], &shorter["total"]), (&json!([]), &json!(1)));

  // A signal without a difference sends nothing: the next line is that of the next difference.
  conversation.change(|_| {});
  std::thread::sleep(std::time::Duration::from_millis(300));
  conversation.change(|detail| detail["working"] = json!(false));
  assert_eq!(client.read()["change"]["from"], shorter["cursor"]);

  let reads = conversation.reads.load(Ordering::SeqCst);
  std::thread::sleep(std::time::Duration::from_millis(500));
  assert_eq!(conversation.reads.load(Ordering::SeqCst), reads);
}

/// The change between the two conversations of the shared fixtures is the one the mobile app is tested to apply.
#[test]
fn sends_the_change_the_phone_reads() {
  let identity = Identity::generate(0).unwrap();
  let fixtures: Value = serde_json::from_str(WIRE).unwrap();
  let conversation = Conversation::new();
  *conversation.detail.lock().unwrap() = fixtures["thread"].clone();
  let server = conversation.serve(&identity);
  let (mut client, _) = watching(&server, &identity, Value::Null);
  conversation.change(|detail| *detail = fixtures["later"].clone());
  let mut change = client.read()["change"].clone();
  let fields = change.as_object_mut().unwrap();
  assert!(fields.remove("from").is_some() && fields.remove("cursor").is_some());
  assert_eq!(change, fixtures["change"]);
}

/// A phone that comes back with its cursor is sent the conversation only when it changed while it was away.
#[test]
fn resumes_from_a_cursor() {
  let identity = Identity::generate(0).unwrap();
  let conversation = Conversation::new();
  let server = conversation.serve(&identity);
  let (client, first) = watching(&server, &identity, Value::Null);
  drop(client);

  let (client, again) = watching(&server, &identity, first["revision"].clone());
  assert_eq!(again, json!({ "id": 2, "unchanged": true }));
  drop(client);

  conversation.detail.lock().unwrap()["writing"] = json!("Hello, world");
  let (mut client, fresh) = watching(&server, &identity, first["revision"].clone());
  assert_eq!(fresh["ok"]["writing"], "Hello, world");
  conversation.change(|detail| detail["writing"] = json!("Hello, world!"));
  let change = client.read()["change"].clone();
  assert_eq!((&change["from"], &change["writing"]), (&fresh["revision"], &json!({ "append": "!" })));
}

/// The connection ends when the application stops observing, so that the phone subscribes again.
#[test]
fn ends_a_watch_that_is_no_longer_observed() {
  let identity = Identity::generate(0).unwrap();
  let conversation = Conversation::new();
  let server = conversation.serve(&identity);
  let (mut client, _) = watching(&server, &identity, Value::Null);
  let signal = conversation.signal.lock().unwrap().take().unwrap();
  let connection = signal.watching();
  drop(signal);
  assert_eq!(client.read(), Value::Null);
  // Told to the application too, which then drops what it observed with.
  for _ in 0..100 {
    if connection.strong_count() == 0 {
      break;
    }
    std::thread::sleep(std::time::Duration::from_millis(10));
  }
  assert_eq!(connection.strong_count(), 0);
}

/// Greets the server and returns the client with the name of the server's record of operations.
fn greeted(server: &Server, identity: &Identity) -> (Client, Value) {
  let mut client = Client::connect(server.port());
  let hello = client.ask(json!({ "id": 1, "method": "hello", "token": identity.token }));
  (client, hello["ok"]["ledger"].clone())
}

/// A request that waits for the application holds up none sent after it on the same connection.
#[test]
fn answers_a_stop_while_a_read_waits() {
  let identity = Identity::generate(0).unwrap();
  let waiting = Arc::new(Mutex::new(None));
  let kept = waiting.clone();
  // The list is answered only when the test says so.
  let server = Server::start(&identity, "Test".into(), move |call| match call.method {
    Method::Overview => *kept.lock().unwrap() = Some(call.reply),
    _ => {
      let _ = call.reply.send(Ok(json!({})));
    }
  })
  .unwrap();
  let (mut client, _) = greeted(&server, &identity);
  client.send(json!({ "id": 2, "method": "overview" }));
  let stopped = client.ask(json!({ "id": 3, "method": "stop", "thread": "a", "operation": "s1" }));
  assert_eq!(stopped["id"], 3);
  assert!(stopped["ok"].is_object());
  // Each request has a thread of its own, so the stop can be answered before the list has reached the application.
  let reply = loop {
    if let Some(reply) = waiting.lock().unwrap().take() {
      break reply;
    }
    std::thread::sleep(std::time::Duration::from_millis(5));
  };
  reply.send(Ok(json!({ "threads": [] }))).unwrap();
  let list = client.read();
  assert_eq!(list["id"], 2);
  assert_eq!(list["ok"]["threads"], json!([]));
}

/// A start or a message sent again after its answer was lost is carried out once and answered as the first time.
#[test]
fn does_an_operation_once_across_connections() {
  let identity = Identity::generate(0).unwrap();
  let asked = Arc::new(AtomicUsize::new(0));
  let waiting = Arc::new(Mutex::new(Vec::new()));
  let (counted, kept) = (asked.clone(), waiting.clone());
  let server = Server::start(&identity, "Test".into(), move |call| {
    counted.fetch_add(1, Ordering::SeqCst);
    kept.lock().unwrap().push(call.reply);
  })
  .unwrap();
  for (number, request) in [
    json!({ "id": 2, "method": "start", "project": "/p", "text": "go", "operation": "a" }),
    json!({ "id": 2, "method": "send", "thread": "t", "text": "go on", "operation": "b" }),
  ]
  .into_iter()
  .enumerate()
  {
    let (mut first, ledger) = greeted(&server, &identity);
    first.send(request.clone());
    while waiting.lock().unwrap().is_empty() {
      std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // The phone is gone before the application is done.
    drop(first);
    let (mut again, same) = greeted(&server, &identity);
    assert_eq!(ledger, same);
    again.send(request.clone());
    waiting.lock().unwrap().pop().unwrap().send(Ok(json!({ "thread": "new" }))).unwrap();
    assert_eq!(again.read()["ok"]["thread"], "new");
    // Also once it is long done, and written in another order.
    let (mut later, _) = greeted(&server, &identity);
    assert_eq!(later.ask(request.clone())["ok"]["thread"], "new");
    assert_eq!(asked.load(Ordering::SeqCst), number + 1);
  }
  // An id stands for one request only.
  let (mut client, _) = greeted(&server, &identity);
  let other = client.ask(json!({ "id": 2, "method": "start", "project": "/p", "text": "something else", "operation": "a" }));
  assert!(other["error"].is_string());
  assert_eq!(asked.load(Ordering::SeqCst), 2);
}

/// A full record forgets what has ended, not the operation that is still under way, so that its next sending is not done again.
#[test]
fn keeps_a_running_operation_when_the_record_is_full() {
  let identity = Identity::generate(0).unwrap();
  let asked = Arc::new(AtomicUsize::new(0));
  let waiting = Arc::new(Mutex::new(None));
  let (counted, kept) = (asked.clone(), waiting.clone());
  let server = Server::start(&identity, "Test".into(), move |call| {
    counted.fetch_add(1, Ordering::SeqCst);
    match call.method {
      Method::Start { .. } => *kept.lock().unwrap() = Some(call.reply),
      _ => {
        let _ = call.reply.send(Ok(json!({})));
      }
    }
  })
  .unwrap();
  let start = json!({ "id": 2, "method": "start", "project": "/p", "text": "go", "operation": "running" });
  let (mut first, _) = greeted(&server, &identity);
  first.send(start.clone());
  let reply = loop {
    if let Some(reply) = waiting.lock().unwrap().take() {
      break reply;
    }
    std::thread::sleep(std::time::Duration::from_millis(5));
  };
  // More than the record holds.
  let (mut other, _) = greeted(&server, &identity);
  for number in 0..300 {
    other.ask(json!({ "id": 3, "method": "stop", "thread": "t", "operation": format!("stop-{number}") }));
  }
  let (mut again, _) = greeted(&server, &identity);
  again.send(start);
  reply.send(Ok(json!({ "thread": "new" }))).unwrap();
  assert_eq!(again.read()["ok"]["thread"], "new");
  assert_eq!(asked.load(Ordering::SeqCst), 301);
}

/// Cancelling a request on an open connection tells the work, and the request is still answered.
#[test]
fn cancels_one_request_of_a_connection() {
  let identity = Identity::generate(0).unwrap();
  let asked = Arc::new(Mutex::new(None));
  let kept = asked.clone();
  let server = Server::start(&identity, "Test".into(), move |call| *kept.lock().unwrap() = Some((call.cancel, call.reply))).unwrap();
  let (mut client, _) = greeted(&server, &identity);
  client.send(json!({ "id": 2, "method": "language", "project": "/p", "path": "a.ts", "version": "v", "action": "diagnostics" }));
  client.send(json!({ "id": 3, "method": "cancel", "request": 2 }));
  let answer = client.read();
  assert_eq!(answer["id"], 2);
  assert!(answer["error"].is_string());
  assert!(asked.lock().unwrap().as_ref().unwrap().0.is_set());
}

/// A restarted server says that it no longer remembers, by a new name of its record.
#[test]
fn names_its_record_anew_after_a_restart() {
  let identity = Identity::generate(0).unwrap();
  let first = server(&identity);
  let before = greeted(&first, &identity).1;
  drop(first);
  let second = server(&identity);
  assert_ne!(greeted(&second, &identity).1, before);
}
