import RemoteCore
import SwiftUI

/// How often the running commands are asked about.
private let lookEvery = Duration.seconds(3)

/// The packages of a project and which of the others each one uses.
struct PackagesView: View {
  let project: String

  private struct Found: Decodable, Sendable { let packages: [Package] }
  private struct Package: Decodable, Sendable, Identifiable {
    let name: String
    let path: String
    let kind: String
    let dependencies: [String]
    var id: String { "\(kind):\(path)" }
  }

  var body: some View {
    RemoteContent(request: .tool(.packages(project: project))) { (found: Found) in
      List(found.packages) { package in
        VStack(alignment: .leading) {
          Text(package.name)
          Text(package.path.isEmpty ? package.kind : "\(package.kind) · \(package.path)").font(.caption).foregroundStyle(.secondary)
          if !package.dependencies.isEmpty {
            Text("Uses \(package.dependencies.joined(separator: ", "))").font(.caption).foregroundStyle(.secondary)
          }
        }
      }
      .overlay { if found.packages.isEmpty { ContentUnavailableView("No packages", systemImage: "shippingbox") } }
    }
    .themedScreen()
    .navigationTitle("Packages")
    .navigationBarTitleDisplayMode(.inline)
  }
}

/// Every terminal of the computer that runs something, with the ways to stop it.
struct RunningCommandsView: View {
  private struct Found: Decodable, Sendable { let commands: [Command] }
  private struct Command: Decodable, Sendable, Identifiable {
    let id: Int
    let command: String
    let project: String?
    let seconds: Int
    let last: String?
  }

  @Environment(Session.self) private var session
  @State private var ending: Command?

  var body: some View {
    RemoteContent(request: .tool(.runningCommands), every: lookEvery) { (found: Found) in
      List(found.commands) { command in
        VStack(alignment: .leading, spacing: 4) {
          Text(command.command).font(.callout.monospaced()).lineLimit(2)
          Text("\(command.project ?? "") · \(Duration.seconds(command.seconds).formatted(.units(allowed: [.hours, .minutes, .seconds])))")
            .font(.caption).foregroundStyle(.secondary)
          if let last = command.last, !last.isEmpty {
            Text(last).font(.caption.monospaced()).foregroundStyle(.secondary).lineLimit(1)
          }
          HStack {
            Button("Stop") { send(command.id, force: false) }
            Button("Force quit…", role: .destructive) { ending = command }
          }
          .buttonStyle(.borderless)
        }
      }
      .overlay { if found.commands.isEmpty { ContentUnavailableView("Nothing is running", systemImage: "terminal") } }
    }
    .themedScreen()
    .navigationTitle("Running commands")
    .navigationBarTitleDisplayMode(.inline)
    .confirmationDialog(
      "End this terminal and everything it started?", isPresented: Binding(get: { ending != nil }, set: { if !$0 { ending = nil } }),
      titleVisibility: .visible, presenting: ending
    ) { command in
      Button("Force quit", role: .destructive) { send(command.id, force: true) }
    }
    .failureAlert()
  }

  private func send(_ id: Int, force: Bool) {
    Task { await session.perform(.tool(.stopCommand(id: id, force: force))) }
  }
}

/// The failures the computer showed, which can be removed from there.
struct NoticesView: View {
  private struct Found: Decodable, Sendable { let notices: [Notice] }
  private struct Notice: Decodable, Sendable, Hashable {
    let time: Int
    let message: String
  }

  @Environment(Session.self) private var session

  var body: some View {
    RemoteContent(request: .tool(.notices), every: lookEvery) { (found: Found) in
      List {
        ForEach(found.notices, id: \.self) { notice in
          VStack(alignment: .leading) {
            Text(notice.message).textSelection(.enabled)
            Text(commitDate(notice.time)).font(.caption).foregroundStyle(.secondary)
          }
          .swipeActions {
            Button("Dismiss", role: .destructive) { dismiss(notice.time, notice.message) }
          }
        }
        if !found.notices.isEmpty { Button("Clear all", role: .destructive) { dismiss(nil, nil) } }
      }
      .overlay { if found.notices.isEmpty { ContentUnavailableView("No notifications", systemImage: "bell") } }
    }
    .themedScreen()
    .navigationTitle("Notifications")
    .navigationBarTitleDisplayMode(.inline)
    .failureAlert()
  }

  private func dismiss(_ time: Int?, _ message: String?) {
    Task { await session.perform(.tool(.dismissNotice(time: time, message: message))) }
  }
}

/// The snippets of a language, one of which is inserted at the cursor.
struct SnippetPicker: View {
  let language: String
  let insert: (String) -> Void

  private struct Found: Decodable, Sendable { let snippets: [Snippet] }
  private struct Snippet: Decodable, Sendable, Hashable {
    let name: String
    let body: String
  }

  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
      RemoteContent(request: .tool(.snippets(language: language))) { (found: Found) in
        List(found.snippets, id: \.self) { snippet in
          Button {
            insert(snippet.body)
            dismiss()
          } label: {
            VStack(alignment: .leading) {
              Text(snippet.name)
              Text(snippet.body).font(.caption.monospaced()).foregroundStyle(.secondary).lineLimit(3)
            }
          }
          .tint(.primary)
        }
        .overlay { if found.snippets.isEmpty { ContentUnavailableView("No snippets for this language", systemImage: "text.append") } }
      }
      .themedScreen()
      .navigationTitle("Insert snippet")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } } }
    }
  }
}
