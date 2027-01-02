import RemoteCore
import SwiftUI

/// What the user asked the computer's language server, as the sheet that shows the answer.
private enum Lookup: Identifiable {
  case problems
  case symbols
  case rename(TextPlace)
  case ask(String, LanguageAction)

  var id: String {
    switch self {
    case .problems: "problems"
    case .symbols: "symbols"
    case .rename: "rename"
    case .ask(let title, _): title
    }
  }
}

/// The language features of the computer for the open file: its problems, and a menu that acts where the cursor is. They need
/// the file as the computer has it, so they wait while the phone has changes of its own.
struct CodeIntelligence: ViewModifier {
  let entry: OpenFiles.Entry
  let file: FileRef

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @State private var lookup: Lookup?
  /// The problems together with the version they were reported for.
  @State private var reported: (version: String, value: Diagnostics)?

  /// The version of the text on screen; nil when the computer cannot be asked about it.
  private var version: String? {
    let editor = entry.editor
    guard session.supports(.language), !editor.isDirty, editor.buffer?.kind == .text else { return nil }
    return editor.buffer?.revision
  }

  /// The problems of the text on screen and no other.
  private var problems: [Diagnostics.Problem] {
    reported.map { $0.version == version ? $0.value.problems : [] } ?? []
  }

  func body(content: Content) -> some View {
    content
      .safeAreaInset(edge: .bottom, spacing: 0) {
        if !problems.isEmpty {
          Button("\(problems.count) problem\(problems.count == 1 ? "" : "s")", systemImage: "exclamationmark.triangle") {
            lookup = .problems
          }
          .font(.footnote)
          .frame(maxWidth: .infinity)
          .padding(.vertical, 6)
          .background(.bar)
        }
      }
      .toolbar {
        ToolbarItem(placement: .topBarTrailing) {
          if session.supports(.language) && entry.editor.buffer?.kind == .text { menu }
        }
      }
      .task(id: version) {
        guard let version else { return }
        // A file without a server has no problems to show; the menu says why when something is asked.
        if let found = try? await session.ask(.diagnostics, about: file, version: version, as: Diagnostics.self) {
          reported = (version, found)
        }
      }
      .sheet(item: $lookup) { lookup in
        if let version {
          NavigationStack {
            sheet(lookup, version: version)
              .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { self.lookup = nil } } }
          }
        }
      }
  }

  private var menu: some View {
    Menu("Code", systemImage: "curlybraces") {
      if version == nil {
        Text(entry.editor.isDirty ? "Save the file to use these" : "Not available for this file")
      } else {
        Section("At the cursor") {
          Button("Show info", systemImage: "info.circle") { at(String(localized: "Info")) { .hover($0) } }
          Button("Go to definition", systemImage: "arrow.turn.down.right") { at(String(localized: "Definition")) { .definition($0) } }
          Button("Find references", systemImage: "list.bullet") { at(String(localized: "References")) { .references($0) } }
          Button("Completions", systemImage: "text.append") { at("Completions") { .completion($0) } }
          Button("Rename…", systemImage: "pencil") { lookup = .rename(entry.view.cursor) }
          Button("Quick Fix…", systemImage: "wrench.and.screwdriver") { at(String(localized: "Quick Fix")) { .fixes($0) } }
        }
        Button("Find symbol…", systemImage: "magnifyingglass") { lookup = .symbols }
        Button("Format document", systemImage: "text.alignleft") { lookup = .ask(String(localized: "Format"), .format) }
        Button("Outline", systemImage: "list.bullet.indent") { lookup = .ask("Outline", .outline) }
        Button("Problems", systemImage: "exclamationmark.triangle") { lookup = .problems }
      }
    }
  }

  private func at(_ title: String, _ action: (TextPlace) -> LanguageAction) {
    lookup = .ask(title, action(entry.view.cursor))
  }

  @ViewBuilder private func sheet(_ lookup: Lookup, version: String) -> some View {
    switch lookup {
    case .problems: ProblemList(file: file, version: version, open: open)
    case .symbols: SymbolSearch(file: file, version: version, open: open)
    case .rename(let place): RenameForm(file: file, version: version, place: place, applied: applied)
    case .ask(let title, let action):
      Group {
        switch action {
        case .hover:
          Answer(action: action, file: file, version: version) { (hover: HoverText) in
            ScrollView {
              Text(hover.text.isEmpty ? String(localized: "Nothing to say about this place.") : hover.text).font(.callout.monospaced())
                .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading).padding()
            }
          }
        case .completion:
          Answer(action: action, file: file, version: version) { (completions: Completions) in
            List(completions.items, id: \.self) { item in
              VStack(alignment: .leading) {
                Text(item.label).font(.callout.monospaced())
                if let detail = item.detail { Text(detail).font(.caption).foregroundStyle(.secondary) }
              }
              .textSelection(.enabled)
            }
            .overlay { if completions.items.isEmpty { ContentUnavailableView("No completions here", systemImage: "text.append") } }
          }
        case .outline:
          Answer(action: action, file: file, version: version) { (outline: Outline) in
            List(Array(outline.symbols.enumerated()), id: \.offset) { _, symbol in
              Button {
                self.lookup = nil
                entry.view.reveal(TextPlace(line: symbol.line, column: 0))
              } label: {
                Text(symbol.name).font(.callout.monospaced()).padding(.leading, CGFloat(symbol.depth) * 16)
              }
              .tint(.primary)
            }
            .overlay { if outline.symbols.isEmpty { ContentUnavailableView("No declarations", systemImage: "list.bullet.indent") } }
          }
        case .format:
          Answer(action: action, file: file, version: version) { (list: FixList) in
            if let change = list.fixes.first {
              PreviewList(preview: change, place: file.place, applied: applied)
            } else {
              ContentUnavailableView("Nothing to format", systemImage: "text.alignleft")
            }
          }
        case .fixes:
          Answer(action: action, file: file, version: version) { (list: FixList) in
            List(list.fixes, id: \.plan) { fix in
              NavigationLink(fix.title ?? String(localized: "Fix")) { PreviewList(preview: fix, place: file.place, applied: applied) }
            }
            .overlay { if list.fixes.isEmpty { ContentUnavailableView("No fixes for this line", systemImage: "wrench.and.screwdriver") } }
          }
        default:
          Answer(action: action, file: file, version: version) { (list: PlaceList) in
            places(list)
          }
        }
      }
      .themedScreen()
      .navigationTitle(title)
      .navigationBarTitleDisplayMode(.inline)
    }
  }

  private func places(_ list: PlaceList) -> some View {
    List {
      ForEach(list.places, id: \.self) { found in
        Button { open(found.path, TextPlace(line: found.line, column: found.column)) } label: {
          VStack(alignment: .leading) {
            Text(found.text ?? found.path).font(.callout.monospaced()).lineLimit(2)
            Text("\(found.path):\(found.line + 1)").font(.caption).foregroundStyle(.secondary)
          }
        }
      }
      if list.outside > 0 {
        Text("\(list.outside) more outside this project.").font(.footnote).foregroundStyle(.secondary)
      }
    }
    .overlay {
      if list.places.isEmpty && list.outside == 0 { ContentUnavailableView("Nothing found", systemImage: "magnifyingglass") }
    }
  }

  /// Shows a place, in this file or another one of the same folder.
  private func open(_ path: String, _ place: TextPlace) {
    lookup = nil
    let target = FileRef(place: file.place, path: path)
    if target == file {
      entry.view.reveal(place)
      return
    }
    // The other file's screen scrolls to the line it is told it was left at.
    model.navigation.setLine(place.line, of: target)
    model.files.entry(of: target, session: session).placed = false
    if model.navigation.destination == .git {
      model.navigation.selections.change = target
    } else {
      model.navigation.selections.file = target
    }
    model.keepNavigation()
  }

  /// Reads the file again after an edit was written.
  private func applied() {
    lookup = nil
    Task { await entry.editor.load() }
  }
}

/// One answer: progress until it is there, or why it is not. Leaving it cancels the request on the computer too.
private struct Answer<Value: Decodable & Sendable, Content: View>: View {
  let action: LanguageAction
  let file: FileRef
  let version: String
  @ViewBuilder let content: (Value) -> Content

  @Environment(Session.self) private var session
  @State private var value: Value?
  @State private var problem: String?

  var body: some View {
    ZStack {
      if let value {
        content(value)
      } else if let problem {
        ContentUnavailableView("Not available", systemImage: "exclamationmark.triangle", description: Text(problem))
      } else {
        ProgressView("Asking the computer…")
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .task(id: action.id) {
      (value, problem) = (nil, nil)
      do {
        value = try await session.ask(action, about: file, version: version, as: Value.self)
      } catch {
        if !Task.isCancelled { problem = error is CancellationError ? String(localized: "The file changed. Ask again.") : error.localizedDescription }
      }
    }
  }
}

extension LanguageAction {
  /// Tells requests apart, so that a changed question is asked again.
  fileprivate var id: String { "\(self)" }
}

private struct ProblemList: View {
  let file: FileRef
  let version: String
  let open: (String, TextPlace) -> Void

  var body: some View {
    Answer(action: .diagnostics, file: file, version: version) { (found: Diagnostics) in
      List(found.problems, id: \.self) { problem in
        Button { open(file.path, problem.place) } label: {
          VStack(alignment: .leading) {
            Label(problem.message, systemImage: problem.severity == "error" ? "xmark.circle" : "exclamationmark.triangle")
            Text("Line \(problem.line + 1)\(problem.source.map { ", \($0)" } ?? "")").font(.caption).foregroundStyle(.secondary)
          }
        }
        .accessibilityLabel("\(problem.severity), line \(problem.line + 1): \(problem.message)")
      }
      .overlay {
        if found.problems.isEmpty {
          ContentUnavailableView(found.reported ? "No problems" : "The server has not reported yet", systemImage: "checkmark.circle")
        }
      }
    }
    .themedScreen()
    .navigationTitle("Problems")
    .navigationBarTitleDisplayMode(.inline)
  }
}

private struct SymbolSearch: View {
  let file: FileRef
  let version: String
  let open: (String, TextPlace) -> Void

  @State private var query = ""

  var body: some View {
    Group {
      if query.isEmpty {
        ContentUnavailableView("Type a name", systemImage: "magnifyingglass")
      } else {
        Answer(action: .symbols(query: query), file: file, version: version) { (list: SymbolList) in
          List(list.symbols, id: \.self) { symbol in
            Button { open(symbol.path, TextPlace(line: symbol.line, column: symbol.column)) } label: {
              VStack(alignment: .leading) {
                Text(symbol.name).font(.callout.monospaced())
                Text("\(symbol.container.map { "\($0), " } ?? "")\(symbol.path)").font(.caption).foregroundStyle(.secondary)
              }
            }
          }
          .overlay { if list.symbols.isEmpty { ContentUnavailableView.search(text: query) } }
        }
      }
    }
    .searchable(text: $query, prompt: "Symbol in this project")
    .autocorrectionDisabled()
    .textInputAutocapitalization(.never)
    .themedScreen()
    .navigationTitle("Find symbol")
    .navigationBarTitleDisplayMode(.inline)
  }
}

private struct RenameForm: View {
  let file: FileRef
  let version: String
  let place: TextPlace
  let applied: () -> Void

  @State private var name = ""
  @State private var submitted: String?

  var body: some View {
    VStack(spacing: 0) {
      HStack {
        TextField("New name", text: $name)
          .autocorrectionDisabled()
          .textInputAutocapitalization(.never)
          .textFieldStyle(.roundedBorder)
          .onSubmit(submit)
        Button("Preview", action: submit).disabled(name.isEmpty)
      }
      .padding()
      if let submitted {
        Answer(action: .rename(place, name: submitted), file: file, version: version) { (preview: EditPreview) in
          PreviewList(preview: preview, place: file.place, applied: applied)
        }
      } else {
        Spacer()
      }
    }
    .themedScreen()
    .navigationTitle("Rename")
    .navigationBarTitleDisplayMode(.inline)
  }

  private func submit() {
    if !name.isEmpty { submitted = name }
  }
}

/// Everything an edit would change, and the button that writes it.
private struct PreviewList: View {
  let preview: EditPreview
  let place: Place
  let applied: () -> Void

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @State private var confirming = false
  @State private var applying = false
  @State private var problem: String?

  var body: some View {
    List {
      if let problem {
        Label(problem, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
      }
      ForEach(preview.files, id: \.path) { file in
        Section(file.path) {
          ForEach(file.hunks, id: \.self) { hunk in
            VStack(alignment: .leading, spacing: 4) {
              Text("Line \(hunk.line)").font(.caption).foregroundStyle(.secondary)
              Text(hunk.before).foregroundStyle(.red).accessibilityLabel("Before: \(hunk.before)")
              Text(hunk.after).foregroundStyle(.green).accessibilityLabel("After: \(hunk.after)")
            }
            .font(.caption.monospaced())
          }
        }
      }
    }
    .safeAreaInset(edge: .bottom) {
      Button(applying ? "Applying…" : "Apply to \(preview.files.count) file\(preview.files.count == 1 ? "" : "s")") {
        confirming = true
      }
      .buttonStyle(.borderedProminent)
      .disabled(applying)
      .padding()
    }
    .confirmationDialog("Change these files on your computer?", isPresented: $confirming, titleVisibility: .visible) {
      Button("Apply") { Task { await apply() } }
    }
  }

  private func apply() async {
    // A file with changes on the phone would be in conflict with what is written.
    let dirty = preview.files.first { model.files.entry(of: FileRef(place: place, path: $0.path), session: session).editor.isDirty }
    if let dirty {
      problem = String(localized: "Save or discard your changes to \(dirty.path) on this phone first.")
      return
    }
    applying = true
    defer { applying = false }
    do {
      _ = try await session.read(.applyEdit(plan: preview.plan), as: Applied.self)
      applied()
    } catch {
      problem = error.localizedDescription
    }
  }
}
