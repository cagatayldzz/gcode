import RemoteCore
import SwiftUI

/// The conversations, grouped by what they ask of the user.
struct ThreadListView: View {
  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  @State private var path: [String] = []
  @State private var query = ""
  @State private var composing = false
  @State private var settings = false

  var body: some View {
    NavigationStack(path: $path) {
      List {
        if let problem = session.problem {
          Label(problem, systemImage: "wifi.exclamationmark").foregroundStyle(.orange)
        }
        if !session.supports(.start) {
          UnsupportedNote("start conversations")
        }
        ForEach(groups, id: \.title) { group in
          Section(group.title) {
            ForEach(group.threads) { thread in
              NavigationLink(value: thread.id) { ThreadRow(thread: thread) }
            }
          }
        }
      }
      .overlay {
        if session.overview == nil && session.problem == nil {
          ProgressView("Connecting…")
        } else if session.overview != nil && groups.isEmpty {
          ContentUnavailableView(query.isEmpty ? "No conversations" : "Nothing found", systemImage: "bubble.left.and.bubble.right")
        }
      }
      .navigationTitle(appName)
      .navigationDestination(for: String.self) { ThreadView(thread: $0) }
      .searchable(text: $query)
      .refreshable { await session.refresh() }
      .toolbar {
        ToolbarItem(placement: .topBarLeading) {
          Button("Settings", systemImage: "gearshape") { settings = true }
        }
        ToolbarItem(placement: .topBarTrailing) {
          Button("New conversation", systemImage: "square.and.pencil") { composing = true }
            .disabled(!session.supports(.start) || session.overview?.projects.isEmpty ?? true)
        }
      }
      .sheet(isPresented: $settings) { SettingsView() }
      .sheet(isPresented: $composing) {
        NewThreadView { path = [$0] }
      }
      .failureAlert()
    }
    // Looks again every few seconds, only while the list is on screen and the app is in front.
    .task(id: Watch(phase: phase, shown: path.isEmpty)) {
      while phase == .active && path.isEmpty && !Task.isCancelled {
        await session.refresh()
        try? await Task.sleep(for: .seconds(3))
      }
    }
  }

  private struct Watch: Equatable {
    let phase: ScenePhase
    let shown: Bool
  }

  private var groups: [(title: String, threads: [ThreadSummary])] {
    let all = (session.overview?.threads ?? []).filter {
      query.isEmpty || $0.title.localizedCaseInsensitiveContains(query) || $0.project.localizedCaseInsensitiveContains(query)
    }
    let pinned = all.filter { $0.pinned && !$0.status.needsUser }
    let rest = all.filter { !$0.pinned || $0.status.needsUser }
    return [
      ("Needs you", rest.filter { $0.status.needsUser }),
      ("Pinned", pinned),
      ("Working", rest.filter { $0.status == .working }),
      ("Open", rest.filter { $0.status == .open || $0.status == .draft }),
      ("Done", rest.filter { $0.status == .done }),
    ].filter { !$0.threads.isEmpty }
  }
}

/// One conversation in the list.
struct ThreadRow: View {
  let thread: ThreadSummary

  var body: some View {
    HStack(spacing: 12) {
      StatusIcon(status: thread.status)
      VStack(alignment: .leading, spacing: 2) {
        Text(thread.title.isEmpty ? "New conversation" : thread.title)
          .fontWeight(thread.unseen ? .semibold : .regular)
          .lineLimit(2)
        HStack(spacing: 4) {
          if !thread.project.isEmpty {
            Text(thread.project)
            Text("·")
          }
          Text(Date(timeIntervalSince1970: TimeInterval(thread.updated)), format: .relative(presentation: .named))
        }
        .font(.caption)
        .foregroundStyle(.secondary)
        .lineLimit(1)
      }
      Spacer(minLength: 0)
      if thread.unseen {
        Circle().fill(.tint).frame(width: 8, height: 8).accessibilityLabel("Unread")
      }
    }
  }
}

/// The mark of a status.
struct StatusIcon: View {
  let status: ThreadStatus

  var body: some View {
    switch status {
    case .working: ProgressView().accessibilityLabel("Working")
    case .approval: icon("exclamationmark.circle.fill", .orange, "Waits for your answer")
    case .changed: icon("plusminus.circle.fill", .orange, "Changes need approval")
    case .pullRequest: icon("arrow.triangle.pull", .purple, "Pull request")
    case .done: icon("checkmark.circle.fill", .green, "Done")
    case .draft, .open: icon("bubble.left", .secondary, "Open")
    }
  }

  private func icon(_ name: String, _ color: Color, _ label: String) -> some View {
    Image(systemName: name).foregroundStyle(color).frame(width: 22).accessibilityLabel(label)
  }
}

/// Says why a control is missing.
struct UnsupportedNote: View {
  /// What cannot be done, as it reads after "cannot".
  let action: String

  init(_ action: String) {
    self.action = action
  }

  var body: some View {
    Label("The app on your computer cannot \(action) from here. Update it there.", systemImage: "info.circle")
      .font(.footnote)
      .foregroundStyle(.secondary)
  }
}

extension View {
  /// Tells the user why what they did failed.
  func failureAlert() -> some View {
    modifier(FailureAlert())
  }
}

private struct FailureAlert: ViewModifier {
  @Environment(Session.self) private var session

  func body(content: Content) -> some View {
    content.alert("That did not work", isPresented: Binding(get: { session.failure != nil }, set: { if !$0 { session.failure = nil } })) {
      Button("OK", role: .cancel) {}
    } message: {
      Text(session.failure ?? "")
    }
  }
}
