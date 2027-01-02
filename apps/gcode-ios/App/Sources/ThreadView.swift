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
  /// What the message box offers; nil until it is read, and on a computer that does not tell.
  @State private var options: ComposerOptions?
  /// The turns whose work was unfolded, by the position of their first entry.
  @State private var unfolded: Set<Int> = []
  /// How wide the conversation is, which says how much of the bar the header may take.
  @State private var width: CGFloat = 0

  private static let end = "end"

  private var detail: ThreadDetail? { feed.detail }

  private var draft: ComposerDraft { model.composers.draft(of: thread, pin: session.pairing.pin) }

  var body: some View {
    ScrollViewReader { proxy in
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 12) {
          if let problem = session.problem {
            Label(problem, systemImage: session.unpaired ? "lock.slash" : "wifi.exclamationmark").font(.subheadline).foregroundStyle(.orange)
          }
          if answeredAlready {
            Label("This request has already been answered.", systemImage: "checkmark.circle")
              .font(.subheadline)
              .foregroundStyle(.secondary)
          }
          if let detail {
            content(detail, proxy)
          }
          Color.clear.frame(height: 1).id(Self.end)
            .onAppear { atEnd = true }
            .onDisappear { atEnd = false }
        }
        .padding()
        // Lines stay readable on a wide screen, as on the computer.
        .frame(maxWidth: Look.readable)
        .frame(maxWidth: .infinity)
      }
      .defaultScrollAnchor(.bottom)
      .scrollDismissesKeyboard(.interactively)
      .onChange(of: feed.cursor) {
        if atEnd { proxy.scrollTo(Self.end, anchor: .bottom) }
      }
      .overlay(alignment: .bottomTrailing) {
        if !atEnd && detail != nil {
          Button("Scroll to the end", systemImage: "chevron.down") {
            withAnimation { proxy.scrollTo(Self.end, anchor: .bottom) }
          }
          .labelStyle(.iconOnly)
          .font(.body.weight(.semibold))
          .foregroundStyle(Color.meta)
          .frame(width: Look.hit, height: Look.hit)
          .floating(in: .circle)
          .contentShape(.circle)
          .buttonStyle(.plain)
          .padding([.trailing, .bottom], 12)
        }
      }
    }
    .overlay {
      if detail == nil && session.problem == nil { ProgressView() }
    }
    .safeAreaInset(edge: .bottom) {
      composer
    }
    .onGeometryChange(for: CGFloat.self, of: \.size.width) { width = $0 }
    .themedScreen()
    .navigationTitle(detail?.summary.title ?? "")
    .navigationBarTitleDisplayMode(.inline)
    // Inside a conversation the message field has the bottom of a phone to itself.
    .toolbar(sizeClass == .compact ? .hidden : .automatic, for: .tabBar)
    .modifier(NoCentredTitle())
    .toolbar {
      if let detail {
        titleItem(detail)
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
    // The model, the mode and the limits are read again when a turn starts or ends and when the app comes back.
    .task(id: "\(phase == .active) \(detail?.working == true) \(detail?.model ?? "")") { await readOptions() }
  }

  /// Reads what the message box offers, on a computer that tells.
  private func readOptions() async {
    guard phase == .active, session.supports(.composer) else { return }
    // A failed read keeps what is shown; the conversation says by itself when the computer is away.
    let read = try? await session.read(.composer(thread: thread), as: ComposerOptions.self)
    if !Task.isCancelled, let read { options = read.value }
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

  /// The header of a messenger: who it is in a capsule beside the way back.
  @ToolbarContentBuilder
  private func titleItem(_ detail: ThreadDetail) -> some ToolbarContent {
    let item = ToolbarItem(placement: .topBarLeading) { header(detail) }
    // The capsule is a glass of its own, so the bar must not put another one around it.
    if #available(iOS 26, *) {
      item.sharedBackgroundVisibility(.hidden)
    } else {
      item
    }
  }

  private func header(_ detail: ThreadDetail) -> some View {
    let place = [detail.summary.project, detail.branch ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
    return HStack(spacing: 8) {
      ProjectAvatar(name: detail.summary.project, size: 34)
      VStack(alignment: .leading, spacing: 0) {
        Text(detail.summary.title.isEmpty ? String(localized: "New conversation") : detail.summary.title)
          .font(.body.weight(.semibold))
          .lineLimit(1)
        if !place.isEmpty {
          Text(place).font(.caption).foregroundStyle(Color.meta).lineLimit(1).truncationMode(.middle)
        }
      }
    }
    .padding(.leading, 5)
    .padding(.trailing, 14)
    .frame(minHeight: Look.hit)
    .floating(in: .capsule)
    // The bar does not grow.
    .dynamicTypeSize(...DynamicTypeSize.xLarge)
    .accessibilityElement(children: .combine)
    // The bar offers a title next to nothing, which would leave the avatar alone. The header takes the width it needs
    // instead, up to what the way back and the menu leave free.
    .modifier(OwnWidth(limit: max(Look.hit, min(420, width - 150))))
  }

  @ViewBuilder
  private func content(_ detail: ThreadDetail, _ proxy: ScrollViewProxy) -> some View {
    let history = feed.history
    // Entries between the older ones held and the newest ones split the transcript in two.
    let gap = session.supports(.entries) ? history.newer(thread: thread, detail) : nil
    let older = gap == nil ? [] : history.items
    let newer = gap == nil ? history.items + detail.items : detail.items
    let first = rows(older.isEmpty ? newer : older, detail, last: older.isEmpty)
    if !session.supports(.entries) {
      if detail.earlier > 0 {
        Text("\(detail.earlier) earlier entries are on your computer.").font(.footnote).foregroundStyle(.secondary)
      }
    } else if let request = history.older(thread: thread, detail) {
      LoadButton(String(localized: "Load earlier entries")) {
        let top = first.first?.id
        await session.load(request, into: feed)
        // What was at the top stays there, with the new entries above it.
        if let top { proxy.scrollTo(top, anchor: .top) }
      }
    }
    ForEach(first) { row in view(row, detail) }
    if let gap {
      LoadButton(String(localized: "Load the entries in between")) { await session.load(gap, into: feed) }
      ForEach(rows(newer, detail, last: true)) { row in view(row, detail) }
    }
    let reviewable = session.supports(.work) && !detail.working && (!detail.changes.isEmpty || detail.branch != nil)
    if !detail.changes.isEmpty || reviewable {
      ChangesView(changes: detail.changes, open: opener(detail), review: reviewable ? { sheet = .work } : nil)
    }
    ForEach(detail.requests) { request in
      RequestCard(thread: thread, request: request) { await look() }
    }
    QueuedMessages(thread: thread, detail: detail, sheet: $sheet) { await look() }
  }

  /// The rows of a run of entries. Only the run that ends the transcript holds the running turn and the text that arrives.
  private func rows(_ items: [Item], _ detail: ThreadDetail, last: Bool) -> [TranscriptRow] {
    // A request that waits says by itself what the assistant is at.
    let working = last && detail.working && detail.requests.isEmpty
    return transcriptRows(items, working: working, writing: last ? detail.writing : "", toggled: unfolded)
  }

  private func view(_ row: TranscriptRow, _ detail: ThreadDetail) -> some View {
    TranscriptRowView(
      row: row, thread: thread, model: detail.model.map(modelName) ?? detail.summary.assistant.capitalized, working: detail.working,
      draft: draft, sheet: $sheet,
      toggle: { turn in
        // Unfolding must not be followed by a jump to the end.
        atEnd = false
        if unfolded.remove(turn) == nil { unfolded.insert(turn) }
      },
      changed: { await look() })
  }

  private var composer: some View {
    VStack(alignment: .leading, spacing: 8) {
      if !session.supports(.send) {
        UnsupportedNote(String(localized: "take messages"))
      }
      if detail?.working == true && !session.supports(.stop) {
        UnsupportedNote(String(localized: "stop a turn"))
      }
      if let options, session.supports(.choose) {
        ScrollView(.horizontal) {
          ComposerChoices(thread: thread, options: options) { await readOptions() }
        }
        .scrollIndicators(.hidden)
        .scrollClipDisabled()
      }
      input.modifier(
        ContinuationBar(thread: thread, entries: detail.map { $0.earlier + $0.items.count } ?? 0, held: $inTerminal) {
          sheet = .continuation
        })
      if detail?.branch != nil || !(options?.windows.isEmpty ?? true) {
        ComposerPlaces(branch: detail?.branch, windows: options?.windows ?? [])
      }
    }
    .frame(maxWidth: Look.readable)
    .frame(maxWidth: .infinity)
    .padding(.horizontal, 12)
    .padding(.vertical, 8)
    .background(Color.canvas)
  }

  /// The attached files and the words in a capsule, with a round button on each side, as in a messenger.
  private var input: some View {
    @Bindable var draft = draft
    return FloatingGroup {
      HStack(alignment: .bottom, spacing: 8) {
        if session.supports(.send) && session.supports(.submit) {
          AttachButton(place: .thread(thread))
            .font(.title3)
            .tint(.primary)
            .frame(width: Look.hit, height: Look.hit)
            .floating(in: .circle)
        }
        VStack(alignment: .leading, spacing: 8) {
          AttachmentList(place: .thread(thread))
          PromptField(title: detail?.working == true ? String(localized: "Message for after this turn") : String(localized: "Message"), text: $draft.text, selection: $selection)
            .lineLimit(1...8)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 11)
        .frame(minHeight: Look.hit)
        .floating(in: .rect(cornerRadius: Look.cardRadius, style: .continuous))
        if session.supports(.send) {
          DictationButton(text: $draft.text, selection: selection)
            .labelStyle(.iconOnly)
            .font(.title3)
            .tint(.primary)
            .frame(width: Look.hit, height: Look.hit)
            .floating(in: .circle)
        }
        // One button, as on the computer: red to stop the turn until something is written to go after it.
        if detail?.working == true && session.supports(.stop) && !written {
          Button("Stop", systemImage: "stop.fill", role: .destructive) {
            Task {
              await session.perform(.stop(thread: thread))
              await look()
            }
          }
          .modifier(RoundAction(color: .red))
        } else if session.supports(.send) {
          // Files go once all of them have arrived; with them the words may be left out.
          let blocked = sending || inTerminal || detail == nil || !tray.ready || !written
          Button("Send", systemImage: "arrow.up") { send() }
            .modifier(RoundAction(color: blocked ? .gray.opacity(0.5) : .brand))
            .keyboardShortcut(.return, modifiers: .command)
            .disabled(blocked)
        }
      }
    }
  }

  private var tray: AttachmentTray { session.tray(for: .thread(thread)) }

  /// Whether there is something to send: words or files.
  private var written: Bool {
    !tray.isEmpty || !draft.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
  }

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

/// Sizes a view by its content up to a limit, whatever width its container offers.
private struct OwnWidth: ViewModifier {
  let limit: CGFloat

  func body(content: Content) -> some View {
    Fitted(limit: limit) { content }
  }

  private struct Fitted: Layout {
    let limit: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
      guard let view = subviews.first else { return .zero }
      let width = min(view.sizeThatFits(.unspecified).width, limit)
      return view.sizeThatFits(ProposedViewSize(width: width, height: nil))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
      subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
  }
}

/// The filled circle that sends or stops.
private struct RoundAction: ViewModifier {
  let color: Color

  func body(content: Content) -> some View {
    content
      .labelStyle(.iconOnly)
      .font(.body.weight(.bold))
      .foregroundStyle(.white)
      .frame(width: Look.hit, height: Look.hit)
      .background(color, in: Circle())
      .contentShape(.circle)
      .buttonStyle(.plain)
  }
}

/// Leaves the middle of the bar empty, since the capsule says the title already. The title itself stays for the way back.
private struct NoCentredTitle: ViewModifier {
  func body(content: Content) -> some View {
    if #available(iOS 18, *) {
      content.toolbar(removing: .title)
    } else {
      content.toolbar { ToolbarItem(placement: .principal) { Color.clear.frame(width: 1, height: 1) } }
    }
  }
}
