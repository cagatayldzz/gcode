/// What sending a request does, which decides how it is scheduled and what a lost answer means.
enum Effect: Equatable, Sendable {
  /// Changes nothing: it may run beside any other request, be given up, and be asked again.
  case read
  /// A finger or a key, sent as it happens: in order, and never sent a second time.
  case live(lane: String)
  /// Changes something. Those of one lane go one after another. `keeps` says that doing it twice would do harm, so that a lost
  /// answer is settled under the same operation id however late the user tries again.
  case write(lane: String, keeps: Bool)
}

extension Request {
  /// What sending it does. Every case is listed, so that a new request has to be sorted here.
  var effect: Effect {
    switch self {
    case .hello, .overview, .thread, .watch, .input, .folder, .file, .git, .terminals, .screen, .previews, .tunnel, .attachment, .usage, .settings, .backupStatus, .findFiles, .projectTests,
      .extensions, .startOptions, .composer, .notes, .note, .buffer, .history, .version, .devices, .frame, .automations, .language,
      .paged:
      .read
    // A message, a picture and a decision of one conversation keep their order, and so does the stop that follows them.
    case .send(let thread, _), .attach(let thread, _, _): .write(lane: "thread:\(thread)", keeps: true)
    case .answer(let thread, _, _, _), .reply(let thread, _, _), .stop(let thread), .choose(let thread, _, _, _): .write(lane: "thread:\(thread)", keeps: false)
    case .start(let project, _, _): .write(lane: "start:\(project)", keeps: true)
    case .toggle: .write(lane: "extensions", keeps: false)
    case .createNote(let ref, _, _), .pinNote(let ref, _): .write(lane: "note:\(ref.project):\(ref.id)", keeps: false)
    case .editNote(let ref, _, _, _), .deleteNote(let ref, _): .write(lane: "note:\(ref.project):\(ref.id)", keeps: true)
    case .save(let place, let path, _): .write(lane: "file:\(place.value):\(path)", keeps: true)
    case .applyEdit: .write(lane: "edits", keeps: true)
    case .saveAutomation: .write(lane: "automations", keeps: true)
    case .switchAutomation: .write(lane: "automations", keeps: false)
    case .runAutomation(let id): .write(lane: "automation:\(id)", keeps: true)
    // Removing what is already gone changes nothing, so a lost answer needs no kept id.
    case .deleteAutomation: .write(lane: "automations", keeps: false)
    case .changeSetting: .write(lane: "settings", keeps: false)
    // The computer starts none while one is under way.
    case .backUpNow: .write(lane: "backup", keeps: false)
    case .trustProject, .runTest: .write(lane: "projects", keeps: false)
    case .touch(let device, _, _, _, _): .live(lane: "device:\(device)")
    case .device(let device, let action):
      switch action {
      case .logs, .screenshot, .video, .builds: .read
      default: .write(lane: "device:\(device)", keeps: false)
      }
    case .organizing(let request): request.effect
    case .push(let request):
      switch request {
      case .event: .read
      // Sending a registration again keeps the same one.
      case .register, .revoke: .write(lane: "push", keeps: false)
      }
    case .tracker(let request): request.effect
    case .repository(let request): request.effect
    case .tool(let request): request.effect
    case .changes(let request): request.effect
    case .browser(let request): request.effect
    case .upload(let request): request.effect
    case .tasks(let request): request.effect
    case .work(let request): request.effect
    case .continuation(let request): request.effect
    case .toolServers(let request): request.effect
    case .find(let request):
      switch request {
      case .search, .preview, .plan: .read
      case .replace, .change: .write(lane: "edits", keeps: true)
      }
    case .terminal(let request):
      switch request {
      case .shells, .console: .read
      case .type(let terminal, _): .live(lane: "terminal:\(terminal.project):\(terminal.id)")
      case .open(let project, _, _): .write(lane: "terminals:\(project)", keeps: false)
      case .close(let terminal): .write(lane: "terminal:\(terminal.project):\(terminal.id)", keeps: false)
      }
    case .managed(let request):
      switch request {
      case .list, .actions: .read
      case .favorite, .open, .cancel, .stop: .write(lane: "projects", keeps: false)
      case .clone, .create, .importFolder, .run: .write(lane: "projects", keeps: true)
      }
    case .hosted(let request):
      switch request {
      case .pulls, .pullDraft, .pull, .pullDiff, .runs, .jobs, .log: .read
      case .openPull(let project, _, _, _, _, _), .review(let project, _, _, _, _, _), .rerun(let project, _, _, _),
        .merge(let project, _, _):
        .write(lane: "hosting:\(project)", keeps: true)
      }
    }
  }

  /// Whether the user is waiting to interrupt or decide, which has a place of its own among the requests in flight.
  var isUrgent: Bool {
    switch self {
    case .stop, .answer, .reply: true
    default: false
    }
  }
}
