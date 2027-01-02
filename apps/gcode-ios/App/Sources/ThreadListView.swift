import RemoteCore
import SwiftUI

/// The conversations, grouped by what they ask of the user.
struct ThreadListView: View {
  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @State private var query = ""
  @State private var settings = false
  @State private var projects = false
  @State private var archive = false
  @State private var tasks = false
  /// What the computer found for the search beyond the listed conversations.
  @State private var found: FoundThreads?

  var body: some View {
    @Bindable var model = model
    Split(selection: $model.navigation.thread, empty: String(localized: "Pick a conversation")) {
      List(selection: $model.navigation.thread) {
        if let problem = session.problem {
          Label(problem, systemImage: session.unpaired ? "lock.slash" : "wifi.exclamationmark").foregroundStyle(.orange)
        }
        if !session.supports(.start) {
          UnsupportedNote(String(localized: "start conversations"))
        }
        ForEach(groups, id: \.title) { group in
          Section(group.title) {
            ForEach(group.threads) { thread in
              NavigationLink(value: thread.id) { ThreadRow(thread: thread) }
                .modifier(OrganizeRow(thread: thread))
            }
          }
        }
        FoundSection(found: found, listed: groups.flatMap(\.threads))
        if session.supports(.threads) && session.older.next(after: session.overview) != nil {
          LoadButton(String(localized: "Load older conversations")) { await session.loadOlderThreads() }
        } else if session.older.isFull {
          Text("Still older conversations are on your computer.").font(.footnote).foregroundStyle(.secondary)
        }
      }
      .overlay {
        if session.overview == nil && session.problem == nil {
          ProgressView("Connecting…")
        } else if session.overview != nil && groups.isEmpty && found?.threads.isEmpty != false {
          ContentUnavailableView(query.isEmpty ? "No conversations" : "Nothing found", systemImage: "bubble.left.and.bubble.right")
        }
      }
      .navigationTitle(appName)
      .searchable(text: $query)
      // Asked once typing pauses; the list itself already filters what it holds.
      .task(id: query) {
        found = nil
        guard !query.isEmpty, session.supports(.findThreads) else { return }
        try? await Task.sleep(for: .milliseconds(400))
        guard !Task.isCancelled else { return }
        found = try? await session.read(.organizing(.find(query: query, archived: true)), as: FoundThreads.self)?.value
      }
      .refreshable {
        // Older pages are not asked for again by themselves, so pulling starts them over.
        session.forgetOlderThreads()
        await session.refresh()
      }
      .toolbar {
        ToolbarItem(placement: .topBarLeading) {
          Button("Settings", systemImage: "gearshape") { settings = true }
        }
        ToolbarItem(placement: .topBarTrailing) {
          Menu("Lists", systemImage: "ellipsis.circle") {
            if session.supports(.findThreads) {
              Button("Archived", systemImage: "archivebox") { archive = true }
            }
            if session.supports(.tasks) {
              Button("Parallel work", systemImage: "person.2") { tasks = true }
            }
            if session.supports(.projects) {
              Button("Projects", systemImage: "folder") { projects = true }
            }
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
      .sheet(isPresented: $archive) { ArchiveView() }
      .sheet(isPresented: $tasks) { TasksView() }
    } detail: { thread in
      ThreadView(thread: thread)
    }
    // A notification leads to its conversation, past the settings.
    .onChange(of: model.route) { (settings, projects, archive, tasks) = (false, false, false, false) }
  }

  private var groups: [(title: String, threads: [ThreadSummary])] {
    let all = session.threads.filter {
      query.isEmpty || $0.title.localizedCaseInsensitiveContains(query) || $0.project.localizedCaseInsensitiveContains(query)
    }
    let pinned = all.filter { $0.pinned && !$0.status.needsUser }
    let rest = all.filter { !$0.pinned || $0.status.needsUser }
    return [
      (String(localized: "Waiting for you"), rest.filter { $0.status == .approval }),
      (String(localized: "Review"), rest.filter { $0.status == .changed || $0.status == .pullRequest }),
      (String(localized: "Pinned"), pinned),
      (String(localized: "Working"), rest.filter { $0.status == .working }),
      (String(localized: "Open"), rest.filter { $0.status == .open || $0.status == .draft }),
      (String(localized: "Done"), rest.filter { $0.status == .done }),
    ].filter { !$0.threads.isEmpty }
  }
}

/// One conversation in the list.
struct ThreadRow: View {
  let thread: ThreadSummary
  @ScaledMetric private var dot = 8.0

  /// What the conversation asks of the user, said in a word beside it.
  private var asks: (String, Color)? {
    switch thread.status {
    case .approval: (String(localized: "Needs answer"), .orange)
    case .changed: (String(localized: "Review"), .orange)
    case .pullRequest: (String(localized: "Pull request"), .purple)
    case .draft, .working, .done, .open: nil
    }
  }

  var body: some View {
    HStack(alignment: .top, spacing: 10) {
      StatusIcon(status: thread.status)
        .padding(.top, 2)
      VStack(alignment: .leading, spacing: 4) {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
          Text(thread.title.isEmpty ? String(localized: "New conversation") : thread.title)
            .font(.subheadline.weight(thread.unseen ? .semibold : .regular))
            .lineLimit(2)
          Spacer(minLength: 0)
          Text(Date(timeIntervalSince1970: TimeInterval(thread.updated)), format: .relative(presentation: .numeric, unitsStyle: .narrow))
            .font(.caption2)
            .foregroundStyle(.secondary)
        }
        HStack(spacing: 6) {
          if let (words, color) = asks {
            Text(words)
              .font(.caption2.weight(.semibold))
              .foregroundStyle(color)
              .padding(.horizontal, 6)
              .padding(.vertical, 2)
              .background(color.opacity(0.14), in: Capsule())
          }
          Text(thread.project)
            .font(.caption)
            .foregroundStyle(.secondary)
            .lineLimit(1)
          Spacer(minLength: 0)
          if thread.unseen {
            Circle().fill(.tint).frame(width: dot, height: dot).accessibilityLabel("Unread")
          }
        }
      }
    }
    .padding(.vertical, 2)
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
    case .approval: icon("exclamationmark.circle.fill", .orange, String(localized: "Waits for your answer"))
    case .changed: icon("plusminus.circle.fill", .orange, String(localized: "Changes need approval"))
    case .pullRequest: icon("arrow.triangle.pull", .purple, String(localized: "Pull request"))
    case .done: icon("checkmark.circle.fill", .green, String(localized: "Done"))
    case .draft, .open: icon("bubble.left", .secondary, String(localized: "Open"))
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
