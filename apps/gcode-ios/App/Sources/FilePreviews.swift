import RemoteCore
import SwiftUI
import UIKit
import WebKit

/// The rendered form of a text file.
struct RenderedView: View {
  let rendering: Rendering
  let text: String

  var body: some View {
    switch rendering {
    case .markdown: MarkdownPreview(text: text)
    case .json: JSONPreview(text: text)
    case .table(let delimiter): TablePreview(rows: table(of: text, delimiter: delimiter))
    case .svg: SVGPreview(text: text)
    }
  }
}

/// Markdown with its headings, fenced code and inline styles.
private struct MarkdownPreview: View {
  let text: String

  /// The text cut before each heading that is not inside a fence.
  private var sections: [(heading: String?, level: Int, body: String)] {
    var found: [(heading: String?, level: Int, body: String)] = [(nil, 0, "")]
    var fenced = false
    for line in text.split(separator: "\n", omittingEmptySubsequences: false) {
      if line.hasPrefix("```") { fenced.toggle() }
      let level = line.prefix { $0 == "#" }.count
      if !fenced && (1...6).contains(level) && line.dropFirst(level).hasPrefix(" ") {
        found.append((String(line.dropFirst(level + 1)), level, ""))
      } else {
        found[found.count - 1].body += line + "\n"
      }
    }
    return found
  }

  var body: some View {
    ScrollView {
      LazyVStack(alignment: .leading, spacing: 10) {
        ForEach(Array(sections.enumerated()), id: \.offset) { _, section in
          if let heading = section.heading {
            Text(heading).font(section.level == 1 ? .title.bold() : section.level == 2 ? .title2.bold() : .headline)
          }
          MarkdownText(section.body)
        }
      }
      .padding()
    }
  }
}

/// A JSON file as a tree.
private struct JSONPreview: View {
  let text: String
  @State private var tree: JSONNode?
  @State private var read = false

  var body: some View {
    Group {
      if let tree {
        List([tree], children: \.children) { node in
          HStack(alignment: .firstTextBaseline) {
            Text(node.label).fontWeight(.medium)
            Spacer()
            Text(node.value).foregroundStyle(.secondary).lineLimit(3)
          }
          .font(.callout.monospaced())
        }
      } else if read {
        ContentUnavailableView("Not valid JSON", systemImage: "curlybraces")
      }
    }
    .onChange(of: text, initial: true) {
      tree = JSONNode.tree(of: text)
      read = true
    }
  }
}

/// A comma or tab separated file as a grid.
private struct TablePreview: View {
  let rows: [[String]]

  var body: some View {
    ScrollView([.horizontal, .vertical]) {
      LazyVStack(alignment: .leading, spacing: 0) {
        ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
          HStack(spacing: 0) {
            ForEach(Array(row.enumerated()), id: \.offset) { _, cell in
              Text(cell).lineLimit(2).frame(width: 140, alignment: .leading).padding(6).border(.quaternary)
            }
          }
          .fontWeight(index == 0 ? .semibold : .regular)
        }
        if rows.count == tableLimit {
          Text("Only the first \(tableLimit) rows are drawn.").font(.footnote).foregroundStyle(.secondary).padding()
        }
      }
      .font(.caption)
    }
  }
}

/// A drawing shown as a picture, where its scripts do not run and it loads nothing.
private struct SVGPreview: UIViewRepresentable {
  let text: String

  func makeUIView(context: Context) -> WKWebView {
    let configuration = WKWebViewConfiguration()
    configuration.defaultWebpagePreferences.allowsContentJavaScript = false
    configuration.websiteDataStore = .nonPersistent()
    return WKWebView(frame: .zero, configuration: configuration)
  }

  func updateUIView(_ view: WKWebView, context: Context) {
    let data = Data(text.utf8).base64EncodedString()
    view.loadHTMLString(
      "<meta name=viewport content='width=device-width'><img style='max-width:100%' src='data:image/svg+xml;base64,\(data)'>",
      baseURL: nil)
  }
}

/// A picture that can be pinched larger.
struct PicturePreview: View {
  let data: Data
  @State private var scale: CGFloat = 1
  @GestureState private var pinch: CGFloat = 1

  var body: some View {
    if let image = UIImage(data: data) {
      GeometryReader { space in
        ScrollView([.horizontal, .vertical]) {
          Image(uiImage: image)
            .resizable()
            .scaledToFit()
            .frame(width: space.size.width * scale * pinch, height: space.size.height * scale * pinch)
            .accessibilityLabel("Picture, \(Int(image.size.width)) by \(Int(image.size.height))")
        }
      }
      .gesture(
        MagnifyGesture()
          .updating($pinch) { value, state, _ in state = value.magnification }
          .onEnded { scale = min(8, max(1, scale * $0.magnification)) })
    } else {
      ContentUnavailableView("This picture cannot be drawn", systemImage: "photo")
    }
  }
}

/// A page of a binary file as bytes.
struct BytesPreview: View {
  let data: Data
  let offset: Int

  var body: some View {
    ScrollView([.horizontal, .vertical]) {
      LazyVStack(alignment: .leading, spacing: 0) {
        ForEach(Array(hexRows(of: data, offset: offset).enumerated()), id: \.offset) { _, row in
          Text(row).fixedSize()
        }
      }
      .font(.caption2.monospaced())
      .padding()
    }
  }
}
