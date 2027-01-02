import RemoteCore
import SwiftUI

/// One conversation: what was said and done, what waits for the user, and the field to go on.
struct ThreadView: View {
  @Environment(\.horizontalSizeClass) private var sizeClass
  let thread: String

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  @State private var feed = ThreadFeed()
  @State private var sending = false
  /// The sheet that is open over the conversation.
  @State private var sheet: ThreadSheet?
  /// Set when the notification that led here asked about something that has been answered since.
  @State private var answeredAlready = false
  /// Whether a terminal of the computer holds the conversation, so that nothing can be sent from here.
  @State private var inTerminal = false
  /// Whether the end of the transcript is on screen, which is when new text is followed.
  @State private var atEnd = true
  /// What is selected in the message field, which dictated words replace.
  @State private var selection: Range<Int>?

  private static let end = "end"

  private var detail: ThreadDetail? { feed.detail }

  private var draft: ComposerDraft { model.composers.draft(of: thread, pin: session.pairing.pin) }

  var body: some View {
    ScrollViewReader { proxy in
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 12) {
          if let problem = session.problem {
            Label(problem, systemImage: session.unpaired ? "lock.slash" : "wifi.exclamationmark").font(.footnote).foregroundStyle(.orange)
          }
          if answeredAlready {
            Label("This request has already been answered.", systemImage: "checkmark.circle")
              .font(.footnote)
              .foregroundStyle(.secondary)
          }
          if let branch = detail?.branch {
            Label(branch, systemImage: "arrow.triangle.branch")
              .font(.footnote)
              .foregroundStyle(.secondary)
              .accessibilityLabel("Branch \(branch)")
          }
          if let detail {
            content(detail, proxy)
          }
          Color.clear.frame(height: 1).id(Self.end)
            .onAppear { atEnd = true }
            .onDisappear { atEnd = false }
        }
        .padding()
      }
      .defaultScrollAnchor(.bottom)
      .scrollDismissesKeyboard(.interactively)
      .onChange(of: feed.cursor) {
        if atEnd { proxy.scrollTo(Self.end, anchor: .bottom) }
      }
    }
    .overlay {
      if detail == nil && session.problem == nil { ProgressView() }
    }
    .safeAreaInset(edge: .bottom) {
      composer
    }
    .navigationTitle(detail?.summary.title ?? "")
    .navigationBarTitleDisplayMode(.inline)
    // Inside a conversation the message field has the bottom of a phone to itself.
    .toolbar(sizeClass == .compact ? .hidden : .automatic, for: .tabBar)
    .toolbar {
      if let detail {
        ThreadMenu(detail: detail, sheet: $sheet) { await look() }
      }
    }
    .sheet(item: $sheet) { ThreadSheetView(sheet: $0, thread: thread, changed: { await look() }, branch: { sheet = .branch }) }
    // The draft stays with the conversation. It is written shortly after typing pauses, and when the screen is left.
    .onAppear { adoptEarlierDraft() }
    .task(id: draft.text) {
      try? await Task.sleep(for: .milliseconds(300))
      if !Task.isCancelled { draft.keep() }
    }
    .onDisappear { draft.keep() }
    .onChange(of: phase) { draft.keep() }
    // Follows the reply as it is written, only while this conversation is on screen and the app is in front.
    .task(id: phase) {
      if phase == .active { await session.follow(thread, into: feed) }
    }
    .task(id: model.route) { await arrive() }
  }

  /// Takes over a draft that an earlier version of the app kept with the navigation.
  private func adoptEarlierDraft() {
    let earlier = model.navigation.draft(of: thread)
    guard !earlier.isEmpty else { return }
    if draft.text.isEmpty {
      draft.text = earlier
      draft.keep()
    }
    model.navigation.setDraft("", of: thread)
    model.keepNavigation()
  }

  /// Opens a changed file in the Code area; nil when the computer cannot show one.
  private func opener(_ detail: ThreadDetail) -> ((String) -> Void)? {
    guard Destination.code.needs.allSatisfy(session.supports) else { return nil }
    return { model.navigation.show($0, of: detail.summary, among: session.overview?.projects ?? []) }
  }

  /// Reads the conversation afresh when a notification led here: what it told of may be gone, and only what is there now is
  /// offered. Nothing is answered.
  private func arrive() async {
    guard let route = model.route, route.thread == thread, route.computer == session.pairing.pin else { return }
    let fresh = await session.look(at: thread, known: nil)
    // A newer notification takes over.
    guard !Task.isCancelled else { return }
    answeredAlready = fresh.map { route.isAnswered(in: $0.0) } ?? false
    model.route = nil
  }

  @ViewBuilder
  private func content(_ detail: ThreadDetail, _ proxy: ScrollViewProxy) -> some View {
    let history = feed.history
    if !session.supports(.entries) {
      if detail.earlier > 0 {
        Text("\(detail.earlier) earlier entries are on your computer.").font(.caption).foregroundStyle(.secondary)
      }
    } else if let request = history.older(thread: thread, detail) {
      LoadButton(String(localized: "Load earlier entries")) {
        let first = history.items.first?.position ?? detail.items.first?.position
        await session.load(request, into: feed)
        // What was at the top stays there, with the new entries above it.
        if let first { proxy.scrollTo(first, anchor: .top) }
      }
    }
    // One list for both, so that an entry which moves into the history stays the same view. Positions tell entries apart.
    ForEach(history.items + detail.items) { item in
      if item.position == detail.earlier, session.supports(.entries), let request = history.newer(thread: thread, detail) {
        LoadButton(String(localized: "Load the entries in between")) { await session.load(request, into: feed) }
      }
      ItemView(item: item, thread: thread)
        .modifier(TranscriptActions(item: item, thread: thread, working: detail.working, draft: draft, sheet: $sheet) { await look() })
    }
    if !detail.writing.isEmpty {
      MarkdownText(detail.writing)
    } else if detail.working && detail.requests.isEmpty {
      HStack(spacing: 8) {
        ProgressView()
        Text("Working…").foregroundStyle(.secondary)
      }
    }
    if !detail.changes.isEmpty {
      ChangesView(changes: detail.changes, branch: detail.branch, open: opener(detail))
    }
    // The same place as the menu's entry, next to what there is to approve.
    if session.supports(.work) && !detail.working && (!detail.changes.isEmpty || detail.branch != nil) {
      Button("Review work", systemImage: "checkmark.seal") { sheet = .work }.font(.footnote)
    }
    ForEach(detail.requests) { request in
      RequestCard(thread: thread, request: request) { await look() }
    }
    QueuedMessages(thread: thread, detail: detail, sheet: $sheet) { await look() }
  }

  private var composer: some View {
    VStack(alignment: .leading, spacing: 8) {
      if !session.supports(.send) {
        UnsupportedNote(String(localized: "take messages"))
      }
      if detail?.working == true && !session.supports(.stop) {
        UnsupportedNote(String(localized: "stop a turn"))
      }
      AttachmentList(place: .thread(thread))
      input.modifier(
        ContinuationBar(thread: thread, entries: detail.map { $0.earlier + $0.items.count } ?? 0, held: $inTerminal) {
          sheet = .continuation
        })
    }
    .padding(.horizontal)
    .padding(.vertical, 8)
    .background(.bar)
  }

  private var input: some View {
    @Bindable var draft = draft
    return HStack(alignment: .bottom, spacing: 8) {
      if session.supports(.send) && session.supports(.submit) {
        AttachButton(place: .thread(thread))
          .font(.title2)
      }
      PromptField(title: detail?.working == true ? String(localized: "Message for after this turn") : String(localized: "Message"), text: $draft.text, selection: $selection)
        .lineLimit(1...6)
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(.background.secondary, in: RoundedRectangle(cornerRadius: 18))
      if session.supports(.send) {
        DictationButton(text: $draft.text, selection: selection)
          .font(.title2)
          .labelStyle(.iconOnly)
      }
      if detail?.working == true && session.supports(.stop) {
        Button("Stop", systemImage: "stop.circle.fill", role: .destructive) {
          Task {
            await session.perform(.stop(thread: thread))
            await look()
          }
        }
        .font(.title)
        .labelStyle(.iconOnly)
      }
      if session.supports(.send) {
        Button("Send", systemImage: "arrow.up.circle.fill") { send() }
          .font(.title)
          .labelStyle(.iconOnly)
          .keyboardShortcut(.return, modifiers: .command)
          // Files go once all of them have arrived; with them the words may be left out.
          .disabled(sending || inTerminal || detail == nil || !tray.ready || (tray.isEmpty && draft.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty))
      }
    }
  }

  private var tray: AttachmentTray { session.tray(for: .thread(thread)) }

  /// Sends the words alone, or with the files that were added to them.
  private func deliver(_ message: String) async -> Bool {
    guard !tray.isEmpty else { return await session.perform(.send(thread: thread, text: message)) }
    do {
      _ = try await tray.submit(to: .thread(thread), text: message, session: session)
      return true
    } catch {
      session.failure = error.localizedDescription
      return false
    }
  }

  private func send() {
    // Held on to, so that an answer arriving after the screen was left still updates this conversation's draft.
    let draft = draft
    let message = draft.text
    sending = true
    Task {
      // The text and the files stay when they could not be sent; what was typed meanwhile stays either way.
      if await deliver(message) {
        draft.sent(message)
        atEnd = true
      }
      sending = false
      await look()
    }
  }

  /// Looks right away after an action, where no subscription does.
  private func look() async {
    await session.look(at: thread, into: feed)
  }
}
