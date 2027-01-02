import RemoteCore
import SwiftUI

/// The conversations, grouped as the thread list of the computer groups them.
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
        ForEach(groups, id: \.group) { group in
          Section {
            ForEach(group.threads) { thread in
              ThreadRow(thread: thread)
                .tag(thread.id)
                .modifier(OrganizeRow(thread: thread))
                // The room around the rows parts them, as on the computer.
                .listRowSeparator(.hidden)
                .listRowBackground(Color.clear)
            }
          } header: {
            ThreadGroupHeading(group: group.group)
          }
        }
        FoundSection(found: found, listed: groups.flatMap(\.threads))
        if session.supports(.threads) && session.older.next(after: session.overview) != nil {
          LoadButton(String(localized: "Load older conversations")) { await session.loadOlderThreads() }
        } else if session.older.isFull {
          Text("Still older conversations are on your computer.").font(.footnote).foregroundStyle(.secondary)
        }
      }
      .listStyle(.plain)
      .overlay {
        if session.overview == nil && session.problem == nil {
          ProgressView("Connecting…")
        } else if session.overview != nil && groups.isEmpty && found?.threads.isEmpty != false {
          ContentUnavailableView(query.isEmpty ? "No conversations" : "Nothing found", systemImage: "bubble.left.and.bubble.right")
        }
      }
      .themedScreen()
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

  private var groups: [(group: ThreadGroup, threads: [ThreadSummary])] {
    threadGroups(
      session.threads.filter {
        query.isEmpty || $0.title.localizedCaseInsensitiveContains(query) || $0.project.localizedCaseInsensitiveContains(query)
      })
  }
}

/// The label that heads a group, with a line under it.
private struct ThreadGroupHeading: View {
  let group: ThreadGroup

  private var title: String {
    switch group {
    case .pinned: String(localized: "Pinned")
    case .recent: String(localized: "Recent")
    case .working: String(localized: "Working")
    case .today: String(localized: "Today")
    case .yesterday: String(localized: "Yesterday")
    case .lastWeek: String(localized: "Last 7 days")
    case .older: String(localized: "Older")
    }
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(Color.meta).textCase(nil)
      Divider()
    }
  }
}

/// One conversation in the list, laid out as on the computer: the mark of its status with its project and the last update,
/// then its title, then the badge of its project with its changed lines, pull request and the word that asks for attention.
struct ThreadRow: View {
  let thread: ThreadSummary
  @ScaledMetric private var dot = 7.0
  @ScaledMetric private var badge = 24.0

  /// Whether the last answer ended and was not looked at yet.
  private var unread: Bool { thread.unseen && thread.status != .working && thread.status != .approval }

  /// The word at the end of the third line, in the order the computer decides it.
  private var corner: (String, Color)? {
    if thread.status == .draft { return (String(localized: "Draft"), .secondary) }
    if thread.discarded == true { return (String(localized: "Discarded"), .secondary) }
    if thread.unmerged == true { return (String(localized: "Unmerged"), .orange) }
    switch thread.status {
    case .approval: return (String(localized: "Waiting"), .orange)
    case .changed: return (String(localized: "Review"), .primary)
    case .pullRequest: return (String(localized: "Review"), .purple)
    case .draft, .working, .done, .open: break
    }
    if unread { return (String(localized: "Unread"), .blue) }
    if thread.merged == true { return (String(localized: "Merged"), .secondary) }
    return nil
  }

  private var project: String { thread.project.isEmpty ? String(localized: "No Project") : thread.project }

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      HStack(spacing: 8) {
        StatusIcon(status: thread.status).font(.subheadline.weight(.semibold))
        Text(project).font(.body).foregroundStyle(Color.meta).lineLimit(1)
        Spacer(minLength: 0)
        if thread.pinned {
          Image(systemName: "pin.fill").font(.subheadline).foregroundStyle(Color.meta).accessibilityLabel("Pinned")
        }
        Text(age).font(.body).foregroundStyle(Color.meta)
        if unread {
          Circle().fill(Color.brand).frame(width: dot + 3, height: dot + 3).accessibilityHidden(true)
        }
      }
      Text(thread.title.isEmpty ? String(localized: "New conversation") : thread.title)
        .font(.title3.weight(.semibold))
        .lineLimit(1)
      HStack(spacing: 8) {
        projectBadge
        Spacer(minLength: 0)
        if let added = thread.added, let removed = thread.removed {
          HStack(spacing: 4) {
            Text(verbatim: "+\(added)").foregroundStyle(.green)
            Text(verbatim: "-\(removed)").foregroundStyle(.red)
          }
          .monospacedDigit()
        }
        if let number = thread.pullRequest {
          chip {
            Image(systemName: thread.merged == true ? "arrow.triangle.merge" : "arrow.triangle.pull")
            Text(verbatim: "#\(number)")
          }
          .foregroundStyle(thread.merged == true ? .purple : .green)
        }
        if let (words, color) = corner {
          chip {
            Circle().fill(color).frame(width: dot, height: dot)
            Text(words).foregroundStyle(.secondary)
          }
        }
      }
      .font(.subheadline)
    }
    .padding(.vertical, 6)
    // The whole row is picked, also the room between its words.
    .contentShape(Rectangle())
    .accessibilityElement(children: .combine)
  }

  /// The project as its first letter in a small square, or a speech bubble without one. The name stands above it.
  private var projectBadge: some View {
    Group {
      if let first = thread.project.first {
        Text(verbatim: first.uppercased())
      } else {
        Image(systemName: "bubble.left.fill")
      }
    }
    .font(.footnote.weight(.semibold))
    .foregroundStyle(Color.meta)
    .frame(width: badge, height: badge)
    .background(Color.card, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
    .accessibilityHidden(true)
  }

  private func chip(@ViewBuilder _ content: () -> some View) -> some View {
    HStack(spacing: 4, content: content)
      .padding(.horizontal, 8)
      .padding(.vertical, 3)
      .background(Color.card, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
  }

  /// How long ago it last did anything, as short as the computer says it.
  private var age: String {
    let seconds = max(0, Int(Date.now.timeIntervalSince1970) - Int(thread.updated))
    return switch seconds {
    case ..<60: String(localized: "now")
    case ..<3600: String(localized: "\(seconds / 60)m")
    case ..<86400: String(localized: "\(seconds / 3600)h")
    default: String(localized: "\(seconds / 86400)d")
    }
  }
}

/// The mark of a status, with the shapes and colors of the computer.
struct StatusIcon: View {
  let status: ThreadStatus
  /// Grows with the text beside it.
  @ScaledMetric private var width = 16.0

  var body: some View {
    switch status {
    case .working: ThinkingDots(width: width).accessibilityLabel("Working")
    case .approval: icon("exclamationmark.circle", .orange, String(localized: "Waits for your answer"))
    case .changed: icon("circle.inset.filled", .primary, String(localized: "Changes need approval"))
    case .pullRequest: icon("circle.inset.filled", .purple, String(localized: "Pull request"))
    case .done: icon("checkmark.circle", .green, String(localized: "Done"))
    case .draft: icon("circle.dashed", .secondary, String(localized: "Draft"))
    case .open: icon("circle", .blue, String(localized: "Open"))
    }
  }

  private func icon(_ name: String, _ color: Color, _ label: String) -> some View {
    Image(systemName: name).foregroundStyle(color).frame(width: width).accessibilityLabel(label)
  }
}

/// The grid of dots of a busy assistant, which light up one after the other.
private struct ThinkingDots: View {
  let width: CGFloat
  @Environment(\.accessibilityReduceMotion) private var still

  var body: some View {
    TimelineView(.animation(minimumInterval: 0.12, paused: still)) { context in
      let step = Int(context.date.timeIntervalSinceReferenceDate / 0.12)
      Grid(horizontalSpacing: width / 8, verticalSpacing: width / 8) {
        ForEach(0..<3, id: \.self) { row in
          GridRow {
            ForEach(0..<3, id: \.self) { column in
              // The light runs along the diagonals.
              Circle().fill(.orange).frame(width: width / 5, height: width / 5)
                .opacity(still || (row + column) % 5 == step % 5 ? 1 : 0.4)
            }
          }
        }
      }
    }
    .frame(width: width, height: width)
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
