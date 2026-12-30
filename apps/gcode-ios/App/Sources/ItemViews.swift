import RemoteCore
import SwiftUI

/// One entry of a transcript.
struct ItemView: View {
  let item: Item
  /// The conversation, whose computer is asked for what was sent cut off.
  let thread: String

  @Environment(Session.self) private var session

  var body: some View {
    switch item.kind {
    case .user:
      Text(item.text ?? "")
        .textSelection(.enabled)
        .padding(12)
        .background(.tint.opacity(0.15), in: RoundedRectangle(cornerRadius: 16))
        .frame(maxWidth: .infinity, alignment: .trailing)
    case .reply:
      MarkdownText(item.text ?? "")
    case .thought:
      DisclosureGroup("Thought") {
        Text(item.text ?? "").font(.footnote).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
      }
      .font(.footnote)
    case .tool:
      DisclosureGroup {
        CodeBlock([item.summary, item.output].compactMap { $0 }.joined(separator: "\n\n"))
        if item.cut == true && session.supports(.toolOutput) {
          FullOutputButton(thread: thread, item: item)
        }
      } label: {
        HStack(spacing: 6) {
          Image(systemName: item.failed == true ? "xmark.circle" : item.output == nil ? "circle.dotted" : "checkmark.circle")
            .foregroundStyle(item.failed == true ? .red : .secondary)
          Text(item.name ?? "").fontWeight(.medium)
          Text(item.summary ?? "").foregroundStyle(.secondary).lineLimit(1)
        }
        .font(.footnote)
      }
    case .worked:
      Text("Worked for \(Duration.milliseconds(item.milliseconds ?? 0).formatted(.units(allowed: [.hours, .minutes, .seconds])))")
        .font(.caption)
        .foregroundStyle(.secondary)
    case .notice:
      Label(item.text ?? "", systemImage: "info.circle").font(.footnote).foregroundStyle(.secondary)
    }
  }
}

/// Text in a fixed width that scrolls sideways and can be copied.
struct CodeBlock: View {
  private let code: String

  init(_ code: String) {
    self.code = code
  }

  var body: some View {
    ScrollView(.horizontal) {
      Text(code).font(.caption.monospaced()).textSelection(.enabled).padding(8)
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(.background.secondary, in: RoundedRectangle(cornerRadius: 8))
  }
}

/// A reply in Markdown: fenced code in blocks of its own, the rest with its inline styles.
struct MarkdownText: View {
  private let text: String

  init(_ text: String) {
    self.text = text
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      // Every second part is inside a fence.
      ForEach(Array(text.components(separatedBy: "```").enumerated()), id: \.offset) { index, part in
        if index % 2 == 1 {
          // The first line of a fence names the language.
          CodeBlock(part.drop { $0 != "\n" }.trimmingCharacters(in: .newlines))
        } else if !part.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
          Text(styled(part.trimmingCharacters(in: .newlines))).textSelection(.enabled)
        }
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }

  private func styled(_ part: String) -> AttributedString {
    let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    return (try? AttributedString(markdown: part, options: options)) ?? AttributedString(part)
  }
}

/// The files the latest turn changed.
struct ChangesView: View {
  let changes: [ChangedFile]
  let branch: String?
  /// Opens one of the files; nil while the computer cannot show them.
  let open: ((String) -> Void)?

  var body: some View {
    DisclosureGroup {
      ForEach(changes) { file in
        if let open {
          Button { open(file.path) } label: { row(file) }
            .accessibilityHint("Opens the file")
        } else {
          row(file)
        }
      }
    } label: {
      Label(branch.map { "\(changes.count) changed files · \($0)" } ?? "\(changes.count) changed files", systemImage: "doc.text")
        .font(.footnote)
    }
  }

  private func row(_ file: ChangedFile) -> some View {
    HStack {
      Text(file.path).lineLimit(1).truncationMode(.head)
      Spacer()
      Text("+\(file.added)").foregroundStyle(.green)
      Text("−\(file.removed)").foregroundStyle(.red)
    }
    .font(.caption.monospaced())
    .accessibilityElement(children: .ignore)
    .accessibilityLabel("\(file.path), \(file.added) lines added, \(file.removed) removed")
  }
}
