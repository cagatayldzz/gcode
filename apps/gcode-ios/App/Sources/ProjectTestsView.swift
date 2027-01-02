import RemoteCore
import SwiftUI

/// How often the list is asked again, so that a run's state follows along.
private let lookEvery = Duration.seconds(5)

/// The tests a project's files declare, by file, each run and stopped in a terminal of the computer.
struct ProjectTestsView: View {
  let project: String

  private struct Found: Decodable, Sendable {
    let trusted: Bool
    let truncated: Bool
    let tests: [Test]
  }

  private struct Test: Decodable, Sendable, Identifiable {
    let id: String
    let file: String
    let name: String
    let line: Int
    let run: Run?
  }

  private struct Run: Decodable, Sendable {
    let state: String
    let code: Int?
    let output: String?

    var running: Bool { state == "running" || state == "stopping" }
  }

  @Environment(Session.self) private var session
  @State private var query = ""
  @State private var debugging = false

  var body: some View {
    RemoteContent(request: .projectTests(project: project), every: lookEvery) { (found: Found) in
      let shown = found.tests.filter { query.isEmpty || $0.id.localizedStandardContains(query) }
      let files = Dictionary(grouping: shown, by: \.file)
      List {
        if !found.trusted { Text("Trust this project to run its tests.").foregroundStyle(.secondary) }
        if session.supports(.debug) { NavigationLink("Debugger") { DebugView(project: project) } }
        ForEach(files.keys.sorted(), id: \.self) { file in
          Section(file) {
            ForEach(files[file] ?? []) { test in row(test, trusted: found.trusted) }
          }
        }
        if found.truncated { Text("Only the first 500 tests are listed.").foregroundStyle(.secondary) }
      }
      .overlay {
        if shown.isEmpty { ContentUnavailableView("No tests", systemImage: "checkmark.seal") }
      }
      .searchable(text: $query, prompt: "Test name")
    }
    .navigationDestination(isPresented: $debugging) { DebugView(project: project) }
    .themedScreen()
    .navigationTitle("Tests")
    .navigationBarTitleDisplayMode(.inline)
    .failureAlert()
  }

  private func row(_ test: Test, trusted: Bool) -> some View {
    DisclosureGroup {
      // Rust and Python tests can be debugged; the debugger screen shows the session.
      if session.supports(.debug) && trusted && (test.file.hasSuffix(".rs") || test.file.hasSuffix(".py")) {
        Button("Debug", systemImage: "ladybug") {
          send(.tool(.debug(project: project, .start(file: test.file, name: test.name))))
          debugging = true
        }
      }
      if let output = test.run?.output, !output.isEmpty {
        Text(output).font(.caption.monospaced()).textSelection(.enabled)
      }
    } label: {
      HStack {
        VStack(alignment: .leading) {
          Text(test.name)
          if let run = test.run {
            Text(describe(run)).font(.caption).foregroundStyle(run.code == 0 || run.running ? Color.secondary : .orange)
          }
        }
        Spacer()
        if test.run?.running == true {
          Button("Stop", systemImage: "stop.fill") { send(.managed(.stop(project: project, name: test.id))) }
        } else {
          Button("Run", systemImage: "play.fill") {
            send(.runTest(project: project, file: test.file, name: test.name, line: test.line))
          }
          .disabled(!trusted)
        }
      }
      .labelStyle(.iconOnly)
      .buttonStyle(.borderless)
    }
  }

  private func describe(_ run: Run) -> String {
    switch run.state {
    case "running": String(localized: "Running")
    case "stopping": String(localized: "Stopping")
    case "stopped": String(localized: "Stopped")
    default: run.code == 0 ? String(localized: "Passed") : String(localized: "Failed")
    }
  }

  private func send(_ request: Request) {
    Task { await session.perform(request) }
  }
}
