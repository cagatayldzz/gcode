import RemoteCore
import SwiftUI
import UIKit

/// What a conversation shows over itself.
enum ThreadSheet: Identifiable {
  /// A sent message to change and send as a new one.
  case edit(Item)
  /// A waiting message to change.
  case queued(QueuedMessage)
  /// The first message of a conversation branched off this one.
  case branch
  /// Where the conversation came from and what was branched off it.
  case lineage
  /// Reviewing, approving, restoring and discarding the conversation's work.
  case work
  /// Moving the conversation to a terminal or back.
  case continuation

  var id: String {
    switch self {
    case .edit(let item): "edit-\(item.position)"
    case .queued(let message): "queued-\(message.id)"
    case .branch: "branch"
    case .lineage: "lineage"
    case .work: "work"
    case .continuation: "continuation"
    }
  }
}

/// An entry of a menu with one of the desktop's icons from the asset catalog, which a button does not take by name itself.
private struct MenuButton: View {
  let title: LocalizedStringKey
  let icon: String
  let action: () -> Void

  var body: some View {
    Button(action: action) { Label(title, image: icon) }
  }
}

/// Pinning and archiving a row of a list.
struct OrganizeRow: ViewModifier {
  let thread: ThreadSummary
  /// Run after a change that was made, for a list that is not the overview.
  var changed: () async -> Void = {}

  @Environment(Session.self) private var session

  private var archived: Bool { thread.archived == true }

  func body(content: Content) -> some View {
    if session.supports(.organize) {
      content
        .swipeActions(edge: .trailing) { archive.tint(.indigo) }
        .swipeActions(edge: .leading) {
          if !archived { pin.tint(.orange) }
        }
        .contextMenu {
          if !archived { pin }
          archive
        }
    } else {
      content
    }
  }

  private var pin: some View {
    MenuButton(title: thread.pinned ? "Unpin" : "Pin", icon: thread.pinned ? "menu-pin-off" : "menu-pin") {
      Task {
        if await session.organize(thread.id, pinned: !thread.pinned) { await changed() }
      }
    }
  }

  private var archive: some View {
    MenuButton(title: archived ? "Restore" : "Archive", icon: archived ? "menu-archive-restore" : "menu-archive") {
      Task {
        if await session.organize(thread.id, archived: !archived) { await changed() }
      }
    }
  }
}

/// The conversations the computer found that the list does not already show, archived ones among them.
struct FoundSection: View {
  let found: FoundThreads?
  let listed: [ThreadSummary]

  @Environment(Session.self) private var session

  var body: some View {
    let shown = Set(listed.map(\.id))
    let others = (found?.threads ?? []).filter { !shown.contains($0.id) && session.inShownProfile($0.profiles) }
    if !others.isEmpty {
      Section("Also on your computer") {
        ForEach(others) { thread in
          ThreadRow(thread: thread)
            .tag(thread.id)
            .modifier(OrganizeRow(thread: thread))
        }
        if found?.more == true {
          Text("More matched. Narrow the search.").font(.footnote).foregroundStyle(.secondary)
        }
      }
    }
  }
}

/// The archived conversations, to read or bring back.
struct ArchiveView: View {
  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @State private var found: FoundThreads?
  @State private var problem: String?

  var body: some View {
    NavigationStack {
      List {
        if let problem {
          Label(problem, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange)
        }
        ForEach(archived) { thread in
          Button {
            model.navigation.thread = thread.id
            dismiss()
          } label: {
            ThreadRow(thread: thread)
          }
          .modifier(OrganizeRow(thread: thread) { await load() })
        }
        if found?.more == true {
          Text("Older ones are on your computer. Search to reach them.").font(.footnote).foregroundStyle(.secondary)
        }
      }
      .overlay {
        if found == nil && problem == nil {
          ProgressView()
        } else if found != nil && archived.isEmpty {
          ContentUnavailableView("Nothing archived", systemImage: "archivebox")
        }
      }
      .themedScreen()
      .navigationTitle("Archived")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Close") { dismiss() }
        }
      }
      .failureAlert()
      .task { await load() }
    }
  }

  /// The archived conversations of the shown profile.
  private var archived: [ThreadSummary] { (found?.threads ?? []).filter { session.inShownProfile($0.profiles) } }

  private func load() async {
    do {
      found = try await session.read(.organizing(.find(query: "", archived: true)), as: FoundThreads.self)?.value
      problem = nil
    } catch {
      problem = error.localizedDescription
    }
  }
}

/// The menu of a conversation: pin, archive, branch and where it came from.
struct ThreadMenu: ToolbarContent {
  let detail: ThreadDetail
  @Binding var sheet: ThreadSheet?
  let changed: () async -> Void

  @Environment(Session.self) private var session

  var body: some ToolbarContent {
    ToolbarItem(placement: .topBarTrailing) {
      Menu("Conversation actions", systemImage: "ellipsis.circle") {
        // Headed and drawn as the menus of the desktop app are.
        Section("Conversation actions") {
          let summary = detail.summary
          if session.supports(.work) {
            MenuButton(title: "Review work", icon: "menu-badge-check") { sheet = .work }
          }
          if session.supports(.continuation) {
            MenuButton(title: "Continue in terminal", icon: "menu-square-terminal") { sheet = .continuation }
          }
          if session.supports(.organize) {
            let archived = summary.archived == true
            if !archived {
              MenuButton(title: summary.pinned ? "Unpin" : "Pin", icon: summary.pinned ? "menu-pin-off" : "menu-pin") {
                organize(pinned: !summary.pinned)
              }
            }
            MenuButton(title: archived ? "Restore" : "Archive", icon: archived ? "menu-archive-restore" : "menu-archive") {
              organize(archived: !archived)
            }
          }
          if session.supports(.branch) && session.supports(.start) {
            MenuButton(title: "Branch in new thread", icon: "menu-git-fork") { sheet = .branch }
          }
          if session.supports(.lineage) {
            MenuButton(title: "Origin and branches", icon: "menu-waypoints") { sheet = .lineage }
          }
        }
      }
      // The icons of a menu take its tint, and the desktop draws them in the colour of the words.
      .tint(.primary)
    }
  }

  private func organize(pinned: Bool? = nil, archived: Bool? = nil) {
    Task {
      if await session.organize(detail.summary.id, pinned: pinned, archived: archived) { await changed() }
    }
  }
}

/// What can be done with one entry of a transcript.
struct TranscriptActions: ViewModifier {
  let item: Item
  let thread: String
  let working: Bool
  let draft: ComposerDraft
  @Binding var sheet: ThreadSheet?
  let changed: () async -> Void

  @Environment(Session.self) private var session

  /// The most of a reply that is quoted, so that a long one does not fill the message box.
  private static let quoted = 2_000

  func body(content: Content) -> some View {
    switch item.kind {
    case .user:
      content.contextMenu {
        copy
        if session.supports(.send) {
          Button("Edit and send again", systemImage: "pencil") { sheet = .edit(item) }
        }
        if session.supports(.regenerate), let at = item.at {
          Button("Try again", systemImage: "arrow.clockwise") {
            Task {
              await session.perform(.organizing(.regenerate(thread: thread, position: item.position, at: at)))
              await changed()
            }
          }
          .disabled(working)
        }
      }
    case .reply:
      content.contextMenu {
        copy
        if session.supports(.send), let text = item.text {
          Button("Quote in reply", systemImage: "quote.opening") {
            let passage = text.count > Self.quoted ? "\(text.prefix(Self.quoted))…" : text
            draft.text = quoting(passage, in: draft.text)
            draft.keep()
          }
        }
      }
    default:
      content
    }
  }

  /// Puts the words of the entry on the clipboard. It needs nothing of the computer, so it is always offered.
  @ViewBuilder
  private var copy: some View {
    if let text = item.text, !text.isEmpty {
      Button("Copy", systemImage: "doc.on.doc") { UIPasteboard.general.string = text }
    }
  }
}

/// The messages that wait for the running turn, each to be changed or taken back while the computer can.
struct QueuedMessages: View {
  let thread: String
  let detail: ThreadDetail
  @Binding var sheet: ThreadSheet?
  let changed: () async -> Void

  @Environment(Session.self) private var session

  var body: some View {
    // An older computer sends the words alone, which can only be shown.
    if let queue = detail.queue {
      ForEach(queue) { message in
        HStack(spacing: 8) {
          Label(message.text, systemImage: "clock").font(.footnote).foregroundStyle(.secondary)
          Spacer(minLength: 0)
          if session.supports(.editQueued) {
            Button("Edit queued message", systemImage: "pencil") { sheet = .queued(message) }.labelStyle(.iconOnly)
          }
          if session.supports(.cancelQueued) {
            Button("Remove from queue", systemImage: "xmark.circle") {
              Task {
                await session.perform(.organizing(.cancelQueued(thread: thread, id: message.id)))
                await changed()
              }
            }
            .labelStyle(.iconOnly)
          }
        }
      }
    } else {
      ForEach(Array(detail.queued.enumerated()), id: \.offset) { _, message in
        Label(message, systemImage: "clock").font(.footnote).foregroundStyle(.secondary)
      }
    }
  }
}

/// The content of a conversation's sheet.
struct ThreadSheetView: View {
  let sheet: ThreadSheet
  let thread: String
  let changed: () async -> Void
  /// Replaces this sheet with the one that branches off the conversation.
  var branch: () -> Void = {}

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session

  var body: some View {
    switch sheet {
    case .edit(let item):
      MessageSheet(title: String(localized: "Send again"), action: String(localized: "Send"), text: item.text ?? "", thread: thread) { text in
        let sent = await session.perform(.send(thread: thread, text: text))
        await changed()
        return sent
      }
    case .queued(let message):
      // One that started meanwhile is refused, which keeps what was written here.
      MessageSheet(title: String(localized: "Queued message"), action: String(localized: "Save"), text: message.text, thread: thread) { text in
        let saved = await session.perform(.organizing(.editQueued(thread: thread, id: message.id, text: text)))
        await changed()
        return saved
      }
    case .branch:
      // The source and its draft stay as they are; only the new conversation is opened.
      MessageSheet(title: String(localized: "Branch in new thread"), action: String(localized: "Start"), text: "", thread: thread) { text in
        guard let branch = await session.branch(thread, text: text) else { return false }
        if model.navigation.thread == thread { model.navigation.thread = branch }
        return true
      }
    case .lineage:
      LineageView(thread: thread)
    case .work:
      WorkSheet(thread: thread)
    case .continuation:
      ContinuationSheet(thread: thread, branch: branch)
    }
  }
}

/// A message written in a sheet, which stays with its words until the computer took it.
private struct MessageSheet: View {
  let title: String
  let action: String
  @State var text: String
  let thread: String
  let submit: (String) async -> Bool

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @State private var sending = false
  /// Set once the computer turned it down, when the words can be moved to the message box.
  @State private var refused = false

  private var empty: Bool { text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

  var body: some View {
    NavigationStack {
      Form {
        TextField("Message", text: $text, axis: .vertical).lineLimit(4...12)
        if refused {
          Button("Keep as draft", systemImage: "square.and.arrow.down") { keep() }
        }
      }
      .themedScreen()
      .navigationTitle(title)
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button(action) { send() }.disabled(sending || empty)
        }
      }
      .failureAlert()
    }
  }

  private func send() {
    sending = true
    Task {
      if await submit(text) {
        dismiss()
      } else {
        refused = true
      }
      sending = false
    }
  }

  /// Puts the words under what already stands in the message box.
  private func keep() {
    let draft = model.composers.draft(of: thread, pin: session.pairing.pin)
    draft.text = draft.text.isEmpty ? text : "\(draft.text)\n\n\(text)"
    draft.keep()
    dismiss()
  }
}

/// Where a conversation came from, what was branched off it and where it works.
private struct LineageView: View {
  let thread: String

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @State private var lineage: Lineage?
  @State private var problem: String?

  var body: some View {
    NavigationStack {
      List {
        if let problem {
          Label(problem, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange)
        }
        if let lineage {
          if let parent = lineage.parent {
            Section("Came from") { row(parent) }
          }
          if !lineage.children.isEmpty {
            Section("Branches") {
              ForEach(lineage.children) { row($0) }
              if lineage.more {
                Text("Older branches are on your computer.").font(.footnote).foregroundStyle(.secondary)
              }
            }
          }
          if lineage.parent == nil && lineage.children.isEmpty {
            Text("Not branched from or into another conversation.").foregroundStyle(.secondary)
          }
          if let worktree = lineage.worktree {
            LabeledContent("Worktree", value: worktree)
          }
          if let session = lineage.session {
            LabeledContent("Assistant session") { Text(session).textSelection(.enabled).font(.caption.monospaced()) }
          }
        } else if problem == nil {
          ProgressView()
        }
      }
      .themedScreen()
      .navigationTitle("Origin and branches")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Close") { dismiss() }
        }
      }
      .task {
        do {
          lineage = try await session.read(.organizing(.lineage(thread: thread)), as: Lineage.self)?.value
        } catch {
          if !Task.isCancelled { problem = error.localizedDescription }
        }
      }
    }
  }

  private func row(_ summary: ThreadSummary) -> some View {
    Button {
      model.navigation.thread = summary.id
      dismiss()
    } label: {
      ThreadRow(thread: summary)
    }
  }
}
