import RemoteCore
import SwiftUI

/// The conversations, grouped by what they ask of the user.
struct ThreadListView: View {
  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @State private var query = ""
  @State private var settings = false
  @State private var projects = false

  var body: some View {
    @Bindable var model = model
    Split(selection: $model.navigation.thread, empty: "Pick a conversation") {
      List(selection: $model.navigation.thread) {
        if let problem = session.problem {
          Label(problem, systemImage: session.unpaired ? "lock.slash" : "wifi.exclamationmark").foregroundStyle(.orange)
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
      .searchable(text: $query)
      .refreshable { await session.refresh() }
      .toolbar {
        ToolbarItem(placement: .topBarLeading) {
          Button("Settings", systemImage: "gearshape") { settings = true }
        }
        if session.supports(.projects) {
          ToolbarItem(placement: .topBarTrailing) {
            Button("Projects", systemImage: "folder") { projects = true }
          }
        }
        if session.supports(.start) {
          ToolbarItem(placement: .topBarTrailing) {
            Button("New conversation", systemImage: "square.and.pencil") { model.composing = true }
              .disabled(session.overview?.projects.isEmpty ?? true)
          }
        }
      }
      .sheet(isPresented: $settings) { SettingsView() }
      .sheet(isPresented: $projects) { ProjectsView() }
    } detail: { thread in
      ThreadView(thread: thread)
    }
    // A notification leads to its conversation, past the settings.
    .onChange(of: model.route) { (settings, projects) = (false, false) }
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
      ("Closed", rest.filter { $0.status == .closed }),
    ].filter { !$0.threads.isEmpty }
  }
}

/// One conversation in the list.
struct ThreadRow: View {
  let thread: ThreadSummary
  @ScaledMetric private var dot = 8.0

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
        Circle().fill(.tint).frame(width: dot, height: dot).accessibilityLabel("Unread")
      }
    }
  }
}

/// The mark of a status.
struct StatusIcon: View {
  let status: ThreadStatus
  /// Grows with the text beside it.
  @ScaledMetric private var width = 22.0

  var body: some View {
    switch status {
    case .working: ProgressView().accessibilityLabel("Working")
    case .approval: icon("exclamationmark.circle.fill", .orange, "Waits for your answer")
    case .changed: icon("plusminus.circle.fill", .orange, "Changes need approval")
    case .pullRequest: icon("arrow.triangle.pull", .purple, "Pull request")
    case .done: icon("checkmark.circle.fill", .green, "Done")
    case .closed: icon("xmark.circle.fill", .secondary, "Closed")
    case .draft, .open: icon("bubble.left", .secondary, "Open")
    }
  }

  private func icon(_ name: String, _ color: Color, _ label: String) -> some View {
    Image(systemName: name).foregroundStyle(color).frame(width: width).accessibilityLabel(label)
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
