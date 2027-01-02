import RemoteCore
import SwiftUI

/// What the user reads before the chat hands its conversation to a terminal, and before it takes it back.
private enum ContinuationText {
  static let toTerminal =
    String(localized: "The chat stops and your computer resumes this session in a terminal. Nothing is sent to the model until something is typed there. What is said there is not shown in the chat.")
  static let toChat =
    String(localized: "The assistant's program in the terminal is ended, with anything it still runs in the background or asks there. What was said there is not shown in the chat.")
}

/// Where a conversation is and the move to the other side, in a sheet of the conversation.
struct ContinuationSheet: View {
  let thread: String
  /// Offers the new conversation that stands in where this one cannot be resumed.
  let branch: () -> Void

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @State private var found: Continuation?
  @State private var problem: String?
  @State private var moving = false

  var body: some View {
    NavigationStack {
      List {
        if let problem {
          Label(problem, systemImage: "exclamationmark.triangle").font(.subheadline).foregroundStyle(.orange)
        }
        if let found {
          content(found)
        } else if problem == nil {
          ProgressView()
        }
      }
      .themedScreen()
      .navigationTitle(found?.inTerminal == true ? "Continue in chat" : "Continue in terminal")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Close") { dismiss() }
        }
      }
      .task { await look() }
      .refreshable { await look() }
    }
  }

  @ViewBuilder
  private func content(_ found: Continuation) -> some View {
    Section {
      Text(found.inTerminal ? ContinuationText.toChat : ContinuationText.toTerminal).font(.subheadline)
    }
    if let reason = found.reason {
      Section {
        Label(reason.message, systemImage: "lock").font(.subheadline).foregroundStyle(.orange)
        Button("Check again", systemImage: "arrow.clockwise") { Task { await look() } }
      }
    }
    if let request = found.move(of: thread) {
      Button(
        found.inTerminal ? "End it there and continue here" : "Resume \(found.assistant) in a terminal",
        systemImage: found.inTerminal ? "bubble.left" : "terminal"
      ) { move(request) }
      .disabled(moving)
    }
    if let terminal = found.terminal {
      Button("Open the terminal", systemImage: "terminal") { show(terminal) }
    }
    if found.offersNewConversation && session.supports(.branch) && session.supports(.start) {
      Section {
        Button("Start a new conversation instead", systemImage: "plus.bubble") { branch() }
      } footer: {
        Text("A new conversation that refers to this one. It is not a resume: the assistant reads what was said when you send.")
      }
    }
  }

  private func look() async {
    do {
      found = try await session.read(.continuation(.look(thread: thread)), as: Continuation.self)?.value
      problem = nil
    } catch {
      problem = error.localizedDescription
    }
  }

  /// A move that fails or is not confirmed is followed by a look, which says where the conversation is now.
  private func move(_ request: ContinuationRequest) {
    moving = true
    Task {
      do {
        let moved = try await session.read(.continuation(request), as: Moved.self)?.value
        if let terminal = moved?.terminal {
          show(terminal)
        } else {
          dismiss()
        }
      } catch {
        await look()
        problem = error.localizedDescription
      }
      moving = false
    }
  }

  private func show(_ terminal: ContinuationTerminal) {
    dismiss()
    model.navigation.open(.terminal(project: terminal.project, id: terminal.id))
    model.keepNavigation()
  }
}

/// Says above the message field that the conversation is in a terminal, while it is. `held` keeps the message from being sent,
/// and its text stays as the draft. It wraps the field, so that it asks also while it shows nothing.
struct ContinuationBar: ViewModifier {
  let thread: String
  /// Changes when the conversation may have changed hands, which is when it is asked again.
  let entries: Int
  @Binding var held: Bool
  let open: () -> Void

  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase

  private struct Look: Equatable {
    let phase: ScenePhase
    let entries: Int
    let held: Bool
  }

  func body(content: Content) -> some View {
    VStack(alignment: .leading, spacing: 8) {
      if held {
        HStack {
          Label("Continues in a terminal", systemImage: "terminal").font(.subheadline).foregroundStyle(.secondary)
          Spacer()
          Button("Move back…", action: open).font(.subheadline)
        }
      }
      content
    }
    // Asked once, and again while a terminal holds it, since the program may end on the computer.
    .task(id: Look(phase: phase, entries: entries, held: held)) {
      repeat {
        guard phase == .active, session.supports(.continuation) else { return }
        let found = try? await session.read(.continuation(.look(thread: thread)), as: Continuation.self)?.value
        if Task.isCancelled { return }
        if let found { held = found.inTerminal }
        if held { try? await Task.sleep(for: .seconds(5)) }
      } while held && !Task.isCancelled
    }
  }
}

/// The way from a terminal back to the chat. A terminal the computer did not start for a conversation says why it has none.
struct TerminalContinuation: ViewModifier {
  let terminal: TerminalRef
  @Binding var asked: Bool

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @State private var thread: String?
  @State private var found: Continuation?
  @State private var message: String?

  func body(content: Content) -> some View {
    content
      .task(id: asked) {
        if asked { await look() }
      }
      .confirmationDialog(
        "Continue in chat?", isPresented: Binding(get: { found != nil }, set: { if !$0 { close() } }),
        titleVisibility: .visible, presenting: found
      ) { found in
        if let thread, let request = found.move(of: thread) {
          Button("End it here and continue in chat") { move(request, to: thread) }
        }
      } message: { _ in
        Text(ContinuationText.toChat)
      }
      .alert("Continue in chat", isPresented: Binding(get: { message != nil }, set: { if !$0 { close() } })) {
        Button("OK", role: .cancel) {}
      } message: {
        Text(message ?? "")
      }
  }

  /// Asks whose terminal this is and, when it is a conversation's, whether it can move.
  private func look() async {
    do {
      let answer = try await session.read(.continuation(.find(terminal)), as: TerminalConversation.self)?.value
      guard let id = answer?.thread else {
        message = answer?.reason?.message
        return
      }
      thread = id
      let looked = try await session.read(.continuation(.look(thread: id)), as: Continuation.self)?.value
      if let reason = looked?.reason {
        message = reason.message
      } else {
        found = looked
      }
    } catch {
      message = error.localizedDescription
    }
  }

  private func move(_ request: ContinuationRequest, to thread: String) {
    Task {
      do {
        _ = try await session.read(.continuation(request), as: Moved.self)
        model.navigation.open(.thread(thread))
        model.keepNavigation()
      } catch {
        message = error.localizedDescription
      }
    }
  }

  private func close() {
    (found, message, asked) = (nil, nil, false)
  }
}
