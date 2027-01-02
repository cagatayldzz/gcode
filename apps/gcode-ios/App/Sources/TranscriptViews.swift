import RemoteCore
import SwiftUI

/// One row of a transcript, laid out as the computer lays it out.
struct TranscriptRowView: View {
  let row: TranscriptRow
  /// The conversation, whose computer is asked for what was sent cut off.
  let thread: String
  /// The model that answers, or the assistant's name until it has said.
  let model: String
  let working: Bool
  let draft: ComposerDraft
  @Binding var sheet: ThreadSheet?
  /// Folds or unfolds the work of a turn.
  let toggle: (Int) -> Void
  let changed: () async -> Void

  var body: some View {
    switch row {
    case .asked(let item):
      AskedView(item: item, thread: thread).modifier(actions(item))
    case .work(let work):
      WorkLine(work: work, model: model) { toggle(work.turn) }
    case .steps(let steps):
      StepsView(steps: steps, thread: thread)
    case .said(let item):
      ReplyBubble(text: item.text ?? "", at: item.at).modifier(actions(item))
    case .writing(let text):
      ReplyBubble(text: text, at: nil)
    case .thinking:
      ThinkingLine()
    case .answer(let answer):
      AnswerView(
        answer: answer, thread: thread, working: working, draft: draft, sheet: $sheet, changed: changed)
    }
  }

  private func actions(_ item: Item) -> TranscriptActions {
    TranscriptActions(item: item, thread: thread, working: working, draft: draft, sheet: $sheet, changed: changed)
  }
}

/// A message of the user, on the trailing side. A long one shows its start until asked for.
private struct AskedView: View {
  let item: Item
  let thread: String

  @State private var whole = false
  /// The attached picture shown by itself.
  @State private var opened: SentMessage.File?

  /// The lines and characters of a long message that show while it is folded.
  private static let shown = (lines: 12, characters: 700)
  /// The scheme of the links the marks in the words are, which never leave the app.
  private static let scheme = "attachment"

  private func long(_ text: String) -> Bool {
    text.count > Self.shown.characters || text.filter(\.isNewline).count >= Self.shown.lines
  }

  /// The words with the mark of each attached picture made a link to it.
  private func linked(_ message: SentMessage) -> AttributedString {
    var words = AttributedString(message.words)
    for file in message.files where file.isPicture {
      guard let range = words.range(of: "[Image #\(file.number)]"), let link = URL(string: "\(Self.scheme):\(file.number)") else { continue }
      words[range].link = link
      words[range].underlineStyle = .single
    }
    return words
  }

  var body: some View {
    let message = SentMessage(item.text ?? "")
    VStack(alignment: .trailing, spacing: 4) {
      if !message.files.isEmpty {
        SentAttachments(files: message.files, thread: thread) { opened = $0 }
      }
      if !message.words.isEmpty {
        let folds = long(message.words)
        // A short message keeps room in its last line for the time; a folded one would cut that room off.
        let inline = !folds && item.at != nil
        VStack(alignment: .trailing, spacing: 6) {
          Text(linked(message) + (inline ? timeRoom : AttributedString()))
            .lineLimit(folds && !whole ? Self.shown.lines : nil)
            .textSelection(.enabled)
            .environment(
              \.openURL,
              OpenURLAction { url in
                guard url.scheme == Self.scheme else { return .systemAction }
                opened = message.files.first { "\(Self.scheme):\($0.number)" == url.absoluteString }
                return .handled
              })
          if folds {
            Button(whole ? "Show less" : "Show more") { whole.toggle() }.font(.footnote)
            if let at = item.at { TimeMark(at: at) }
          }
        }
        .overlay(alignment: .bottomTrailing) {
          if inline, let at = item.at { TimeMark(at: at).offset(y: 3) }
        }
        .padding(.horizontal, 13)
        .padding(.vertical, 9)
        .bubbleSurface(own: true)
      } else if let at = item.at {
        TimeMark(at: at)
      }
    }
    .frame(maxWidth: .infinity, alignment: .trailing)
    .padding(.leading, 48)
    .padding(.trailing, 6)
    .padding(.top, 10)
    .sheet(item: $opened) { SentPictureSheet(file: $0, thread: thread) }
  }

  /// Invisible, as wide as the time, and never broken into two lines.
  private var timeRoom: AttributedString {
    guard let at = item.at else { return AttributedString() }
    var room = AttributedString("\u{A0}\u{A0}\u{A0}\(TimeMark.words(at))")
    room.font = .caption.monospacedDigit()
    room.foregroundColor = .clear
    return room
  }
}

/// When a message was said.
private struct TimeMark: View {
  let at: UInt64

  static func words(_ at: UInt64) -> String {
    Date(timeIntervalSince1970: TimeInterval(at)).formatted(.dateTime.hour().minute())
  }

  var body: some View {
    Text(verbatim: Self.words(at)).font(.caption.monospacedDigit()).foregroundStyle(Color.meta).fixedSize()
  }
}

/// What the assistant wrote, in an incoming bubble. It is wider than a person's message, for code and tables.
private struct ReplyBubble: View {
  let text: String
  let at: UInt64?

  var body: some View {
    VStack(alignment: .trailing, spacing: 4) {
      MarkdownText(text)
      if let at { TimeMark(at: at) }
    }
    .padding(.horizontal, 13)
    .padding(.vertical, 10)
    .bubbleSurface(own: false)
    .padding(.leading, 6)
    .padding(.trailing, 16)
  }
}

/// The small square that leads a line of the work.
private struct WorkTile: View {
  let symbol: String
  var fill = Color.card

  @ScaledMetric(relativeTo: .subheadline) private var side = 22.0

  var body: some View {
    Image(systemName: symbol)
      .font(.caption)
      .frame(width: side, height: side)
      .background(fill, in: Circle())
      .accessibilityHidden(true)
  }
}

/// Which model answers and how long it has been working, or worked. A finished turn's work unfolds from here.
private struct WorkLine: View {
  let work: TranscriptRow.Work
  let model: String
  let toggle: () -> Void

  var body: some View {
    if work.folds {
      Button(action: toggle) { line }
        .buttonStyle(.plain)
        .accessibilityHint(work.open ? "Hides the steps" : "Shows the steps")
    } else {
      line
    }
  }

  private var line: some View {
    HStack(spacing: 8) {
      WorkTile(symbol: "sparkles", fill: .orange.opacity(0.2))
      words
      if work.folds {
        Image(systemName: work.open ? "chevron.down" : "chevron.right").font(.caption)
      }
      Spacer(minLength: 0)
    }
    .font(.subheadline)
    .foregroundStyle(.secondary)
    .frame(minHeight: 28)
    .contentShape(Rectangle())
  }

  @ViewBuilder
  private var words: some View {
    if work.working, let asked = work.askedAt {
      // Counts up by itself while the turn runs.
      TimelineView(.periodic(from: .now, by: 1)) { context in
        Text("\(model) · Working \(duration(context.date.timeIntervalSince1970 - TimeInterval(asked)))")
      }
    } else if work.working {
      Text("\(model) · Working…")
    } else if let milliseconds = work.milliseconds {
      Text("\(model) worked for \(duration(TimeInterval(milliseconds) / 1000))")
    } else {
      Text("\(model) stopped")
    }
  }

  private func duration(_ seconds: TimeInterval) -> String {
    Duration.seconds(max(0, seconds.rounded(.down))).formatted(.units(allowed: [.hours, .minutes, .seconds], width: .narrow))
  }
}

/// A small moving mark that shows while nothing else says that the assistant is at work.
private struct ThinkingLine: View {
  @ScaledMetric(relativeTo: .subheadline) private var side = 30.0

  var body: some View {
    HStack(spacing: 10) {
      Image(systemName: "waveform")
        .symbolEffect(.variableColor.iterative)
        .font(.subheadline.weight(.bold))
        .foregroundStyle(.white)
        .frame(width: side, height: side)
        .background(Color.blue.gradient, in: Circle())
        .accessibilityHidden(true)
      Text("Thinking…").font(.body.weight(.medium))
    }
    .padding(.vertical, 4)
  }
}

/// A group of tool calls on one line: what runs now, else what one call did, else a summary by kind. It unfolds to its calls.
private struct StepsView: View {
  let steps: TranscriptRow.Steps
  let thread: String

  /// Turns around whether the group is open, which a running one of several calls is by itself.
  @State private var toggled = false
  @State private var earlier = false

  /// How many of the newest calls an unfolded group lists before the earlier ones are asked for.
  private static let listed = 5

  private var calls: [Item] { steps.items.filter { $0.kind == .tool } }
  private var open: Bool { toggled != steps.live }

  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      Button {
        toggled.toggle()
      } label: {
        head
      }
      .buttonStyle(.plain)
      if open {
        VStack(alignment: .leading, spacing: 4) {
          details
        }
        .padding(.leading, 14)
        .overlay(alignment: .leading) { Capsule().fill(.quaternary).frame(width: 1.5).padding(.leading, 5) }
      }
    }
    .font(.subheadline)
    .foregroundStyle(.secondary)
  }

  private var head: some View {
    let running = calls.first { $0.position == steps.running }
    let failed = calls.filter { $0.failed == true }.count
    let symbol: String
    let words: String
    if steps.live {
      (symbol, words) = ("square.stack.3d.up", String(localized: "Running \(calls.count) steps"))
    } else if let running {
      (symbol, words) = (ToolKind(running.name ?? "").symbol, ToolWords.phrase(running.name ?? "", running: true))
    } else if calls.count == 1, let only = calls.first {
      (symbol, words) = (ToolKind(only.name ?? "").symbol, only.about ?? ToolWords.phrase(only.name ?? "", running: false))
    } else {
      (symbol, words) = ToolWords.group(calls)
    }
    return HStack(spacing: 8) {
      WorkTile(symbol: symbol)
      Text(words).lineLimit(1)
      if steps.running != nil || steps.live {
        ProgressView().controlSize(.mini)
      }
      if failed > 0 {
        Text(calls.count == 1 ? String(localized: "Failed") : String(localized: "\(failed) failed")).foregroundStyle(.red)
      }
      Image(systemName: open ? "chevron.down" : "chevron.right").font(.caption)
      Spacer(minLength: 0)
    }
    .frame(minHeight: 28)
    .contentShape(Rectangle())
  }

  @ViewBuilder
  private var details: some View {
    // One call is already said by the line above, so only what it was asked and answered is left to show.
    if calls.count == 1, let only = calls.first {
      ForEach(steps.items.filter { $0.kind == .thought }) { ThoughtLine(item: $0) }
      CallOutput(item: only, thread: thread)
    } else {
      let hidden = max(0, calls.count - Self.listed)
      if hidden > 0 {
        Button(earlier ? String(localized: "Show fewer steps") : String(localized: "\(hidden) earlier steps"), systemImage: earlier ? "chevron.up" : "chevron.down") {
          earlier.toggle()
        }
        .buttonStyle(.bordered)
        .controlSize(.mini)
      }
      let from = earlier ? 0 : calls.dropFirst(hidden).first?.position ?? 0
      ForEach(steps.items.filter { earlier || hidden == 0 || $0.position >= from }) { item in
        if item.kind == .thought {
          ThoughtLine(item: item)
        } else {
          CallLine(item: item, thread: thread, running: item.position == steps.running)
        }
      }
    }
  }
}

/// What the assistant thought: its first line, unfolding to all of it.
private struct ThoughtLine: View {
  let item: Item

  @State private var open = false

  var body: some View {
    // The preview is plain text, so the marks of a heading or of bold words are left out.
    let first = (item.text ?? "").split(whereSeparator: \.isNewline).first.map(String.init) ?? ""
    let preview = String(first.drop { $0 == "#" || $0 == " " }).replacingOccurrences(of: "**", with: "")
    VStack(alignment: .leading, spacing: 4) {
      Button {
        open.toggle()
      } label: {
        HStack(spacing: 6) {
          Image(systemName: "brain")
          Text(open ? String(localized: "Thought") : preview).lineLimit(1)
          Spacer(minLength: 0)
        }
        .frame(minHeight: 24)
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      if open {
        Text(item.text ?? "").textSelection(.enabled).padding(.leading, 22)
      }
    }
  }
}

/// One call in the list of a group: what it did and to what. A tap shows all it was asked and what came back.
private struct CallLine: View {
  let item: Item
  let thread: String
  let running: Bool

  @State private var open = false

  var body: some View {
    let name = item.name ?? ""
    let target = ToolWords.target(name, item.summary ?? "")
    VStack(alignment: .leading, spacing: 4) {
      Button {
        open.toggle()
      } label: {
        HStack(spacing: 6) {
          if let about = item.about {
            Text(about).lineLimit(1)
          } else if ToolKind(name) == .command {
            // A command nobody described speaks for itself.
            Text(target).font(.footnote.monospaced()).lineLimit(1)
          } else {
            Text(ToolWords.phrase(name, running: running))
            Text(target).foregroundStyle(.tertiary).lineLimit(1).truncationMode(.middle)
          }
          if running { ProgressView().controlSize(.mini) }
          Spacer(minLength: 0)
          Image(systemName: open ? "chevron.down" : "chevron.right").font(.caption)
        }
        .foregroundStyle(item.failed == true ? AnyShapeStyle(.red) : AnyShapeStyle(.secondary))
        .frame(minHeight: 24)
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      if open {
        CallOutput(item: item, thread: thread)
      }
    }
  }
}

/// What a call was asked and what came back, with the way to the rest of what was sent cut off.
private struct CallOutput: View {
  let item: Item
  let thread: String

  @Environment(Session.self) private var session

  var body: some View {
    CodeBlock([item.summary, item.output].compactMap { $0 }.joined(separator: "\n\n"))
    if item.cut == true && session.supports(.toolOutput) {
      FullOutputButton(thread: thread, item: item)
    }
  }
}

/// The answer of a turn, what went wrong and what can be done with it.
private struct AnswerView: View {
  let answer: TranscriptRow.Answer
  let thread: String
  let working: Bool
  let draft: ComposerDraft
  @Binding var sheet: ThreadSheet?
  let changed: () async -> Void

  @Environment(Session.self) private var session

  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      if let reply = answer.reply {
        ReplyBubble(text: reply.text ?? "", at: reply.at)
          .modifier(TranscriptActions(item: reply, thread: thread, working: working, draft: draft, sheet: $sheet, changed: changed))
      }
      ForEach(answer.notices) { notice($0) }
      if answer.reply != nil {
        HStack(spacing: 18) {
          CopyButton(text: answer.text)
          if session.supports(.send) {
            Button("Quote in reply", systemImage: "arrowshape.turn.up.left") {
              draft.text = quoting(String(answer.text.prefix(2_000)), in: draft.text)
              draft.keep()
            }
          }
          if session.supports(.branch) && session.supports(.start) {
            Button("Branch in new thread", systemImage: "arrow.triangle.branch") { sheet = .branch }
          }
        }
        .labelStyle(.iconOnly)
        .buttonStyle(.borderless)
        .font(.subheadline)
        .foregroundStyle(.tertiary)
        .padding(.leading, 12)
      }
    }
  }

  @ViewBuilder
  private func notice(_ item: Item) -> some View {
    // Stopping is something that was done on purpose, so it is not shown as a failure.
    if item.text == "error_during_execution" {
      Text("Stopped").foregroundStyle(.secondary)
    } else if item.event != nil {
      // Something that happened to the conversation is a quiet mark in its history.
      Label(item.text ?? "", systemImage: "info.circle")
        .font(.footnote)
        .foregroundStyle(.secondary)
        .frame(maxWidth: .infinity)
    } else {
      Label(item.text ?? "", systemImage: "exclamationmark.circle")
        .font(.subheadline)
        .foregroundStyle(.red)
        .textSelection(.enabled)
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.red.opacity(0.1), in: RoundedRectangle(cornerRadius: 10))
    }
  }
}

/// The files the latest turn changed, with the way to review them.
struct ChangesView: View {
  let changes: [ChangedFile]
  /// Opens one of the files; nil while the computer cannot show them.
  let open: ((String) -> Void)?
  /// Opens the review; nil while there is nothing to approve from here.
  let review: (() -> Void)?

  @State private var shown = false

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      if !changes.isEmpty {
        Button {
          shown.toggle()
        } label: {
          HStack(spacing: 8) {
            Image(systemName: "doc.text")
            Text("\(changes.count) changed files")
            Text(verbatim: "+\(changes.reduce(0) { $0 + $1.added })").foregroundStyle(.green)
            Text(verbatim: "−\(changes.reduce(0) { $0 + $1.removed })").foregroundStyle(.red)
            Spacer(minLength: 0)
            Image(systemName: shown ? "chevron.down" : "chevron.right").font(.caption)
          }
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
      }
      if shown {
        ForEach(changes) { file in
          if let open {
            Button { open(file.path) } label: { row(file) }
              .accessibilityHint("Opens the file")
          } else {
            row(file)
          }
        }
      }
      if let review {
        Button("Review work", systemImage: "checkmark.seal", action: review)
          .buttonStyle(.bordered)
          .controlSize(.small)
      }
    }
    .font(.subheadline)
    .card(padding: 12)
  }

  private func row(_ file: ChangedFile) -> some View {
    HStack {
      Text(file.path).lineLimit(1).truncationMode(.head)
      Spacer()
      Text(verbatim: "+\(file.added)").foregroundStyle(.green)
      Text(verbatim: "−\(file.removed)").foregroundStyle(.red)
    }
    .font(.footnote.monospaced())
    .accessibilityElement(children: .ignore)
    .accessibilityLabel("\(file.path), \(file.added) lines added, \(file.removed) removed")
  }
}
