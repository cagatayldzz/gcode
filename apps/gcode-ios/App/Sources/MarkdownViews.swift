import RemoteCore
import SwiftUI
import UIKit

/// Text in a fixed width that scrolls sideways, under a line that names its language and copies it.
struct CodeBlock: View {
  private let code: String
  private let language: String

  init(_ code: String, language: String = "") {
    self.code = code
    self.language = language
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      HStack {
        Text(language).font(.caption2.monospaced()).foregroundStyle(.secondary)
        Spacer()
        CopyButton(text: code)
      }
      .padding(.horizontal, 10)
      .padding(.top, 6)
      ScrollView(.horizontal) {
        Text(code).font(.caption.monospaced()).textSelection(.enabled).padding(.horizontal, 10).padding(.bottom, 10).padding(.top, 2)
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(Color(.secondarySystemBackground), in: RoundedRectangle(cornerRadius: 10))
  }
}

/// Copies a text; a check stands in its place for a moment.
struct CopyButton: View {
  let text: String

  @State private var copied = false

  var body: some View {
    Button(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc") {
      UIPasteboard.general.string = text
      copied = true
    }
    .labelStyle(.iconOnly)
    .font(.caption)
    .foregroundStyle(.secondary)
    .buttonStyle(.borderless)
    // The copy sign comes back after a moment.
    .task(id: copied) {
      guard copied else { return }
      try? await Task.sleep(for: .seconds(1.5))
      copied = false
    }
  }
}

/// A reply in Markdown: headings, lists, quotes, tables and fenced code, each laid out as such.
struct MarkdownText: View {
  private let text: String

  init(_ text: String) {
    self.text = text
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      // Blocks are only ever added at the end, as a reply arrives, so their places tell them apart.
      ForEach(Array(markdownBlocks(text).enumerated()), id: \.offset) { _, block in
        view(block)
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }

  @ViewBuilder
  private func view(_ block: MarkdownBlock) -> some View {
    switch block {
    case .paragraph(let words):
      Text(styled(words)).textSelection(.enabled)
    case .heading(let level, let words):
      Text(styled(words))
        .font(level == 1 ? .title3.bold() : level == 2 ? .headline : .subheadline.bold())
        .padding(.top, 4)
        .accessibilityAddTraits(.isHeader)
    case .code(let language, let code):
      CodeBlock(code, language: language)
    case .list(let lines):
      list(lines)
    case .quote(let words):
      Text(styled(words))
        .foregroundStyle(.secondary)
        .textSelection(.enabled)
        .padding(.leading, 12)
        .overlay(alignment: .leading) { Capsule().fill(.quaternary).frame(width: 3) }
    case .table(let header, let rows):
      table(header, rows)
    case .rule:
      Divider()
    }
  }

  private func list(_ lines: [ListLine]) -> some View {
    VStack(alignment: .leading, spacing: 6) {
      ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
        HStack(alignment: .firstTextBaseline, spacing: 8) {
          if let done = line.done {
            Image(systemName: done ? "checkmark.square.fill" : "square")
              .foregroundStyle(.secondary)
              .accessibilityLabel(done ? "Done" : "Open")
          } else {
            Text(verbatim: line.number.map { "\($0)." } ?? "•").foregroundStyle(.secondary).monospacedDigit()
          }
          Text(styled(line.words)).textSelection(.enabled)
        }
        .padding(.leading, CGFloat(line.level) * 18)
      }
    }
  }

  /// A table scrolls sideways, since a phone seldom has room for all of it.
  private func table(_ header: [String], _ rows: [[String]]) -> some View {
    ScrollView(.horizontal) {
      Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: 6) {
        GridRow {
          ForEach(Array(header.enumerated()), id: \.offset) { _, cell in Text(styled(cell)).fontWeight(.semibold) }
        }
        Divider()
        ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
          GridRow {
            ForEach(Array(row.enumerated()), id: \.offset) { _, cell in Text(styled(cell)) }
          }
        }
      }
      .font(.footnote)
      .textSelection(.enabled)
      .padding(10)
    }
    .background(Color(.secondarySystemBackground), in: RoundedRectangle(cornerRadius: 10))
  }

  private func styled(_ part: String) -> AttributedString {
    let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    return (try? AttributedString(markdown: part, options: options)) ?? AttributedString(part)
  }
}
