import RemoteCore
import SwiftUI
import UIKit

/// The open terminals of the current project and of the home folder, with what can be started there, beside what one shows.
struct TerminalsView: View {
  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  /// What each folder has; the empty name is the home folder.
  @State private var lists: [String: ShellList] = [:]
  @State private var problem: String?
  /// The terminal whose closing is being confirmed.
  @State private var closing: TerminalRef?
  /// The saved connection that is about to be opened, so that its route is shown first.
  @State private var connecting: SavedConnection?

  private struct SavedConnection: Equatable {
    let name: String
    let project: String
  }

  var body: some View {
    @Bindable var model = model
    Split(selection: $model.navigation.selections.terminal, empty: String(localized: "Pick a terminal")) {
      List(selection: $model.navigation.selections.terminal) {
        if let problem {
          Label(problem, systemImage: "wifi.exclamationmark").font(.footnote).foregroundStyle(.orange)
        }
        if let project = model.navigation.project {
          sections(String(localized: "Project"), of: project)
        }
        sections(String(localized: "Home folder"), of: "")
        if session.supports(.shells), lists.values.contains(where: { !$0.granted }) {
          Text("To type and open terminals here, allow it on your computer under Settings → Mobile.")
            .font(.footnote).foregroundStyle(.secondary)
        }
      }
      .refreshable { await read() }
      .modifier(ProjectMenu())
      .modifier(BranchContext(project: model.navigation.project))
      .toolbar {
        ToolbarItem(placement: .topBarTrailing) { newMenu }
      }
      // Terminals come and go on the computer, so the lists are read again while on screen.
      .task(id: Reading(project: model.navigation.project, phase: phase, reload: model.reload)) {
        while phase == .active && !Task.isCancelled {
          await read()
          try? await Task.sleep(for: .seconds(3))
        }
      }
      .confirmationDialog(
        "Open this SSH connection?", isPresented: Binding(get: { connecting != nil }, set: { if !$0 { connecting = nil } }),
        titleVisibility: .visible, presenting: connecting
      ) { saved in
        Button("Connect to \(saved.name)") { open(.ssh(saved.name), in: saved.project) }
      } message: { saved in
        // Where it goes, before anything starts: the phone reaches only the computer, which makes the connection itself.
        Text(
          String(localized: "Phone → \(model.catalog.current?.title ?? String(localized: "your computer")) → \(saved.name). The computer connects with its saved SSH settings and keys, in a new terminal there."))
      }
      .confirmationDialog(
        "Close this terminal? What runs in it is ended.", isPresented: Binding(get: { closing != nil }, set: { if !$0 { closing = nil } }),
        titleVisibility: .visible, presenting: closing
      ) { ref in
        Button("Close terminal", role: .destructive) {
          Task {
            if await session.perform(.terminal(.close(ref))), model.navigation.selections.terminal == ref {
              model.navigation.selections.terminal = nil
            }
            await read()
          }
        }
      }
    } detail: { terminal in
      if session.supports(.console) {
        ConsoleView(terminal: terminal).id(terminal)
      } else {
        ScreenView(terminal: terminal)
      }
    }
  }

  private struct Reading: Equatable {
    let project: String?
    let phase: ScenePhase
    let reload: Int
  }

  /// New shells and saved connections, for the project or the home folder.
  @ViewBuilder private var newMenu: some View {
    let project = model.navigation.project ?? ""
    let list = lists[project]
    if list?.granted == true {
      Menu("New terminal", systemImage: "plus") {
        if !project.isEmpty {
          Button("Shell in the project") { open(.shell, in: project) }
        }
        Button("Shell in the home folder") { open(.shell, in: "") }
        if let saved = list?.ssh, !saved.isEmpty {
          Menu("SSH connection") {
            ForEach(saved, id: \.self) { name in
              Button(name) { connecting = SavedConnection(name: name, project: project) }
            }
          }
        }
      }
    }
  }

  private func read() async {
    // A computer that only lists terminals is shown the way it can be.
    let folders = [model.navigation.project, ""].compactMap({ $0 })
    do {
      for project in folders {
        if session.supports(.shells) {
          lists[project] = try await session.read(.terminal(.shells(project: project)), as: ShellList.self)?.value
        } else {
          let old = try await session.read(.terminals(project: project), as: TerminalList.self)?.value.terminals
          lists[project] = old.map { ShellList(looking: $0) }
        }
      }
      problem = nil
    } catch {
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }

  /// Opens a terminal and goes to it. The request has an id of its own, so that trying again opens no second one.
  private func open(_ start: ShellStart, in project: String) {
    let request = UUID().uuidString
    Task {
      do {
        let opened = try await session.read(.terminal(.open(project: project, request: request, start: start)), as: OpenedShell.self)
        await read()
        // Another computer may have been chosen meanwhile, whose selection this terminal is not.
        if let opened, model.session === session { model.navigation.selections.terminal = TerminalRef(project: project, id: opened.value.terminal) }
      } catch {
        session.failure = error.localizedDescription
      }
    }
  }

  @ViewBuilder private func sections(_ title: String, of project: String) -> some View {
    Section(title) {
      if let list = lists[project] {
        if list.terminals.isEmpty {
          Text("No open terminals").foregroundStyle(.secondary)
        }
        ForEach(list.terminals) { row($0, of: project, granted: list.granted) }
      } else if problem == nil {
        ProgressView()
      }
    }
    if let list = lists[project], !list.tasks.isEmpty {
      Section("Tasks") {
        ForEach(list.tasks) { task in
          Button {
            open(.task(task.id), in: project)
          } label: {
            VStack(alignment: .leading) {
              HStack {
                Text(task.name)
                Spacer()
                if let status = task.status { Text(status).font(.caption).foregroundStyle(.secondary) }
              }
              Text(task.command).font(.caption.monospaced()).foregroundStyle(.secondary).lineLimit(1)
            }
          }
          .disabled(!list.trusted)
          .accessibilityHint("Runs the task, or shows the terminal it runs in")
        }
        if !list.trusted {
          Text("Trust the project on your computer to run its tasks.").font(.footnote).foregroundStyle(.secondary)
        }
      }
    }
  }

  private func row(_ terminal: ShellList.Shell, of project: String, granted: Bool) -> some View {
    let ref = TerminalRef(project: project, id: terminal.id)
    return NavigationLink(value: ref) {
      VStack(alignment: .leading) {
        Text(terminal.title)
        Text(subtitle(of: terminal)).font(.caption).foregroundStyle(.secondary)
      }
      // A further pane of a tab is set in under the first.
      .padding(.leading, (terminal.pane ?? 0) > 0 ? 16 : 0)
    }
    .swipeActions {
      if granted {
        Button("Close") { closing = ref }.tint(.red)
      }
    }
    .contextMenu {
      if granted {
        Button("Split right", systemImage: "rectangle.split.2x1") { open(.split(terminal: terminal.id, down: false), in: project) }
        Button("Split down", systemImage: "rectangle.split.1x2") { open(.split(terminal: terminal.id, down: true), in: project) }
        Button("Close", systemImage: "xmark", role: .destructive) { closing = ref }
      }
    }
  }

  private func subtitle(of terminal: ShellList.Shell) -> String {
    guard session.supports(.shells) else { return terminal.program.map { String(localized: "Running \($0)") } ?? String(localized: "Waiting") }
    let place = terminal.tab.map { String(localized: "Tab \($0 + 1)") + (terminal.pane.map { $0 > 0 ? String(localized: ", pane \($0 + 1)") : "" } ?? "") } ?? String(localized: "Beside a conversation")
    return terminal.program.map { String(localized: "\(place) · Running \($0)") } ?? place
  }
}

/// The size of the console's text, and of one of its characters.
private enum ConsoleFont {
  static let size: CGFloat = 11
  static let cell: CGSize = {
    let font = UIFont.monospacedSystemFont(ofSize: size, weight: .regular)
    return CGSize(width: ("0" as NSString).size(withAttributes: [.font: font]).width, height: font.lineHeight)
  }()
}

/// One terminal as it is written, with the keys a phone keyboard lacks. Leaving the screen or the app only stops following;
/// coming back shows the same program.
struct ConsoleView: View {
  let terminal: TerminalRef

  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  @State private var feed = ConsoleFeed()
  @State private var keyboard = ConsoleKeyboard()
  /// The connection that carries what is typed, so that it never waits behind the conversations.
  @State private var keys: (any RemoteCalling)?
  @State private var line = ""
  @State private var control = false
  @State private var history = 200
  /// Whether the program takes the phone's width while it is followed here.
  @State private var fit = true
  @State private var size: ConsoleSize?
  /// Set while the user asks to continue this terminal's conversation in the chat.
  @State private var toChat = false

  var body: some View {
    VStack(spacing: 0) {
      output
      if feed.screen?.input == true, feed.screen?.ended == false {
        keyBar
        entry
      }
    }
    .themedScreen()
    .navigationTitle(feed.screen?.title ?? String(localized: "Terminal"))
    .navigationBarTitleDisplayMode(.inline)
    .toolbar {
      ToolbarItem(placement: .topBarTrailing) { options }
      if session.supports(.continuation) {
        ToolbarItem(placement: .topBarTrailing) {
          Button("Continue in chat", systemImage: "bubble.left") { toChat = true }
        }
      }
    }
    .modifier(TerminalContinuation(terminal: terminal, asked: $toChat))
    .safeAreaInset(edge: .top) {
      if let problem = keyboard.failure ?? feed.problem {
        Label(problem, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange).padding(.horizontal)
      }
    }
    .task(id: Following(phase: phase, history: history, size: fit ? size : nil, measured: size != nil)) {
      // Following starts once the screen is measured, so the program is not resized twice.
      guard phase == .active, size != nil else { return }
      let connection = await session.connection()
      await feed.follow(.console(terminal, history: history, size: fit ? size : nil), over: connection)
      await connection.close()
    }
    .task { keys = await session.connection() }
    .onDisappear {
      let keys = keys
      Task {
        await keyboard.drain()
        await keys?.close()
      }
    }
  }

  private struct Following: Equatable {
    let phase: ScenePhase
    let history: Int
    let size: ConsoleSize?
    let measured: Bool
  }

  private var output: some View {
    ScrollView([.vertical, .horizontal]) {
      if let screen = feed.screen {
        LazyVStack(alignment: .leading, spacing: 0) {
          ForEach(Array(screen.rows.enumerated()), id: \.offset) { index, row in
            Text(attributed(row, caret: screen.caret.flatMap { $0.count == 2 && $0[0] == index && !screen.ended ? $0[1] : nil }))
              .fixedSize()
              .frame(height: ConsoleFont.cell.height, alignment: .leading)
          }
          if screen.ended {
            Text(screen.status.map { "Ended with status \($0)" } ?? "Ended").foregroundStyle(.gray)
          }
        }
        .font(.system(size: ConsoleFont.size, design: .monospaced))
        .foregroundStyle(Color(white: 0.9))
        .textSelection(.enabled)
        .padding(8)
      }
    }
    .defaultScrollAnchor(.bottomLeading)
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .background(Color.black)
    .overlay {
      if feed.screen == nil && feed.problem == nil { ProgressView().tint(.white) }
    }
    .onGeometryChange(for: CGSize.self) { $0.size } action: { measure($0) }
  }

  /// The characters that fit. The keyboard covering part of the screen does not shrink the program.
  private func measure(_ space: CGSize) {
    let columns = max(Int((space.width - 16) / ConsoleFont.cell.width), 20)
    let lines = max(Int((space.height - 16) / ConsoleFont.cell.height), 5)
    let tallest = size?.columns == columns ? max(size?.lines ?? 0, lines) : lines
    size = ConsoleSize(columns: columns, lines: tallest)
  }

  private func attributed(_ row: [ConsoleSpan], caret: Int?) -> AttributedString {
    var text = AttributedString()
    for span in row {
      var run = AttributedString(span.text)
      run.foregroundColor = span.foreground.map(color)
      run.backgroundColor = span.background.map(color)
      var traits: InlinePresentationIntent = []
      if span.bold { traits.insert(.stronglyEmphasized) }
      if span.italic { traits.insert(.emphasized) }
      run.inlinePresentationIntent = traits
      if span.underline { run.underlineStyle = .single }
      if span.strikeout { run.strikethroughStyle = .single }
      text += run
    }
    if let caret {
      let length = text.characters.count
      if length <= caret { text += AttributedString(String(repeating: " ", count: caret - length + 1)) }
      let start = text.characters.index(text.startIndex, offsetBy: caret)
      let range = start..<text.characters.index(after: start)
      text[range].backgroundColor = Color(white: 0.7)
      text[range].foregroundColor = .black
    }
    // An empty row still takes its line.
    return text.characters.isEmpty ? AttributedString(" ") : text
  }

  private func color(_ value: Int) -> Color {
    Color(red: Double(value >> 16 & 0xff) / 255, green: Double(value >> 8 & 0xff) / 255, blue: Double(value & 0xff) / 255)
  }

  private var keyBar: some View {
    ScrollView(.horizontal) {
      HStack {
        Button("^C") { send(Typed(key: "c", control: true)) }.accessibilityLabel("Interrupt")
        Toggle("Ctrl", isOn: $control).toggleStyle(.button)
        Button("Esc") { send(Typed(key: "escape")) }
        Button("Tab") { send(Typed(key: "tab")) }
        key("arrow.up", "up", String(localized: "Up"))
        key("arrow.down", "down", String(localized: "Down"))
        key("arrow.left", "left", String(localized: "Left"))
        key("arrow.right", "right", String(localized: "Right"))
        key("delete.left", "backspace", String(localized: "Delete"))
        key("return", "enter", String(localized: "Return"))
      }
      .buttonStyle(.bordered)
      .font(.footnote.monospaced())
      .padding(.horizontal)
      .padding(.vertical, 4)
    }
  }

  private func key(_ icon: String, _ name: String, _ label: String) -> some View {
    Button {
      send(Typed(key: name, control: control))
      control = false
    } label: {
      Image(systemName: icon)
    }
    .accessibilityLabel(label)
  }

  private var entry: some View {
    TextField(control ? "Letter to send with Ctrl" : "Command or text", text: $line)
      .font(.body.monospaced())
      .textInputAutocapitalization(.never)
      .autocorrectionDisabled()
      .submitLabel(.send)
      .textFieldStyle(.roundedBorder)
      .padding([.horizontal, .bottom], 8)
      .onSubmit {
        send(Typed(text: line, key: "enter"))
        line = ""
      }
      .onChange(of: line) { _, typed in
        // With Ctrl on, the next letter is a key and not text.
        guard control, let letter = typed.last else { return }
        send(Typed(key: letter.lowercased(), control: true))
        control = false
        line = String(typed.dropLast())
      }
  }

  private var options: some View {
    Menu("Terminal options", systemImage: "ellipsis.circle") {
      Toggle("Fit to this screen", isOn: $fit)
      if (feed.screen?.earlier ?? 0) > 0, history < 2000 {
        Button("Show earlier output") { history = min(history + 500, 2000) }
      }
      if let commands = feed.screen?.commands, !commands.isEmpty {
        Menu("Command history") {
          ForEach(commands.suffix(20).reversed()) { command in
            Button {
              line = command.command
            } label: {
              Label(command.command, systemImage: command.status.map { $0 == 0 ? "checkmark" : "xmark" } ?? "hourglass")
            }
          }
        }
      }
    }
  }

  private func send(_ typed: Typed) {
    guard let keys else { return }
    keyboard.send(.type(terminal, typed), over: keys)
  }
}

/// The end of what a terminal of an older computer shows.
private struct ScreenView: View {
  let terminal: TerminalRef

  var body: some View {
    RemoteContent(request: .screen(project: terminal.project, terminal: terminal.id), every: .seconds(2)) { (screen: TerminalScreen) in
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 0) {
          ForEach(Array(rows(of: screen.text).enumerated()), id: \.offset) { _, row in
            Text(row.text.isEmpty ? " " : row.text).frame(maxWidth: .infinity, alignment: .leading)
          }
        }
        .font(.caption2.monospaced())
        .textSelection(.enabled)
        .padding(.horizontal)
      }
      .defaultScrollAnchor(.bottom)
    }
    .themedScreen()
    .navigationTitle("Terminal")
    .navigationBarTitleDisplayMode(.inline)
  }
}
