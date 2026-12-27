import RemoteCore
import SwiftUI

/// One conversation: what was said and done, what waits for the user, and the field to go on.
struct ThreadView: View {
  let thread: String

  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  @State private var feed = ThreadFeed()
  @State private var text = ""
  @State private var sending = false
  /// Whether the end of the transcript is on screen, which is when new text is followed.
  @State private var atEnd = true

  private static let end = "end"

  private var detail: ThreadDetail? { feed.detail }

  var body: some View {
    ScrollViewReader { proxy in
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 12) {
          if let problem = session.problem {
            Label(problem, systemImage: "wifi.exclamationmark").font(.footnote).foregroundStyle(.orange)
          }
          if let detail {
            content(detail)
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
    .safeAreaInset(edge: .bottom) { composer }
    .navigationTitle(detail?.summary.title ?? "")
    .navigationBarTitleDisplayMode(.inline)
    .failureAlert()
    // Follows the reply as it is written, only while this conversation is on screen and the app is in front.
    .task(id: phase) {
      if phase == .active { await session.follow(thread, into: feed) }
    }
  }

  @ViewBuilder
  private func content(_ detail: ThreadDetail) -> some View {
    if detail.earlier > 0 {
      Text("\(detail.earlier) earlier entries are on your computer.").font(.caption).foregroundStyle(.secondary)
    }
    ForEach(detail.items) { ItemView(item: $0) }
    if !detail.writing.isEmpty {
      MarkdownText(detail.writing)
    } else if detail.working && detail.requests.isEmpty {
      HStack(spacing: 8) {
        ProgressView()
        Text("Working…").foregroundStyle(.secondary)
      }
    }
    if !detail.changes.isEmpty {
      ChangesView(changes: detail.changes, branch: detail.branch)
    }
    ForEach(detail.requests) { request in
      RequestCard(thread: thread, request: request) { await look() }
    }
    ForEach(Array(detail.queued.enumerated()), id: \.offset) { _, message in
      Label(message, systemImage: "clock").font(.footnote).foregroundStyle(.secondary)
    }
  }

  private var composer: some View {
    VStack(alignment: .leading, spacing: 8) {
      if !session.supports(.send) {
        UnsupportedNote("take messages")
      }
      if detail?.working == true && !session.supports(.stop) {
        UnsupportedNote("stop a turn")
      }
      input
    }
    .padding(.horizontal)
    .padding(.vertical, 8)
    .background(.bar)
  }

  private var input: some View {
    HStack(alignment: .bottom, spacing: 8) {
      TextField(detail?.working == true ? "Message for after this turn" : "Message", text: $text, axis: .vertical)
        .lineLimit(1...6)
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(.background.secondary, in: RoundedRectangle(cornerRadius: 18))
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
      Button("Send", systemImage: "arrow.up.circle.fill") { send() }
        .font(.title)
        .labelStyle(.iconOnly)
        .disabled(sending || !session.supports(.send) || detail == nil || text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
    }
  }

  private func send() {
    let message = text
    sending = true
    Task {
      // The text stays in the field when it could not be sent.
      if await session.perform(.send(thread: thread, text: message)) {
        if text == message { text = "" }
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
