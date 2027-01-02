import RemoteCore
import SwiftUI

/// Where drafts are kept on the phone.
let draftsFolder = URL.applicationSupportDirectory.appending(path: "drafts", directoryHint: .isDirectory)

/// The editors and views of the open files, kept while their tabs are.
@MainActor final class OpenFiles {
  final class Entry {
    let editor: FileEditor
    let view: CodeEditorView
    /// Whether the view has been taken to the line it was left at.
    var placed = false

    @MainActor init(file: FileRef, session: Session) {
      editor = FileEditor(file: file, session: session, drafts: DraftStore(root: draftsFolder, pin: session.pairing.pin))
      view = CodeEditorView(file: file.path)
      view.changed = { [editor] in editor.edit($0) }
      view.saveRequested = { [editor] in Task { await editor.save() } }
    }
  }

  private var entries: [FileRef: Entry] = [:]

  func entry(of file: FileRef, session: Session) -> Entry {
    if let entry = entries[file] { return entry }
    let entry = Entry(file: file, session: session)
    entries[file] = entry
    return entry
  }

  /// Forgets a closed tab. Its draft stays.
  func close(_ file: FileRef) {
    entries[file]?.editor.keep()
    entries[file] = nil
  }

  func closeAll() {
    // What was typed last is written before the editors go, for when this computer is used again.
    entries.values.forEach { $0.editor.keep() }
    entries = [:]
  }
}

/// One file under the row of tabs: an editor where the computer can save, and only its text otherwise.
struct FileView: View {
  let file: FileRef

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session

  var body: some View {
    if session.supports(.buffer) {
      VStack(spacing: 0) {
        FileTabs(file: file)
        EditorScreen(entry: model.files.entry(of: file, session: session), file: file).id(file)
      }
      .themedScreen()
      .navigationTitle(file.name)
      .navigationBarTitleDisplayMode(.inline)
      .onChange(of: file, initial: true) { model.navigation.selections.opened(file) }
    } else {
      ReadOnlyFileView(file: file)
    }
  }
}

/// The open files of the project.
private struct FileTabs: View {
  let file: FileRef

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session

  var body: some View {
    let tabs = model.navigation.selections.tabs ?? []
    ScrollView(.horizontal, showsIndicators: false) {
      HStack(spacing: 4) {
        ForEach(tabs, id: \.self) { tab in
          let dirty = model.files.entry(of: tab, session: session).editor.isDirty
          HStack(spacing: 4) {
            Button { show(tab) } label: {
              Text(dirty ? "• \(tab.name)" : tab.name).lineLimit(1)
            }
            .accessibilityLabel(dirty ? String(localized: "\(tab.path), not saved") : tab.path)
            .accessibilityAddTraits(tab == file ? .isSelected : [])
            Button("Close \(tab.name)", systemImage: "xmark") { close(tab) }.labelStyle(.iconOnly).font(.caption2)
          }
          .font(.footnote)
          .padding(.horizontal, 10)
          .padding(.vertical, 6)
          .background(tab == file ? AnyShapeStyle(.tint.opacity(0.15)) : AnyShapeStyle(.quaternary), in: Capsule())
          .buttonStyle(.plain)
        }
      }
      .padding(.horizontal, 8)
      .padding(.vertical, 4)
    }
    .background(.bar)
  }

  private func show(_ tab: FileRef) {
    if model.navigation.destination == .git {
      model.navigation.selections.change = tab
    } else {
      model.navigation.selections.file = tab
    }
  }

  private func close(_ tab: FileRef) {
    model.files.close(tab)
    let next = model.navigation.selections.close(tab)
    if tab == file {
      if model.navigation.destination == .git {
        model.navigation.selections.change = next
      } else {
        model.navigation.selections.file = next
      }
    }
    model.keepNavigation()
  }
}

private struct EditorScreen: View {
  let entry: OpenFiles.Entry
  let file: FileRef

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  @State private var rendered = false
  @State private var resolving = false
  @State private var history = false
  @State private var jumping = false
  @State private var snippets = false
  @State private var line = ""
  @State private var discarding = false

  private var editor: FileEditor { entry.editor }
  private var rendering: Rendering? { Rendering(file: file.path) }

  var body: some View {
    content
      .safeAreaInset(edge: .top, spacing: 0) { banners }
      .toolbar { actions }
      .modifier(CodeIntelligence(entry: entry, file: file))
      .task(id: Reading(phase: phase, reload: model.reload)) {
        while phase == .active && !Task.isCancelled {
          await editor.load()
          try? await Task.sleep(for: .seconds(5))
        }
      }
      .onDisappear { keep() }
      .onChange(of: phase) { keep() }
      .sheet(isPresented: $resolving) { ConflictSheet(editor: editor) }
      .sheet(isPresented: $history) { HistorySheet(editor: editor) }
      .sheet(isPresented: $snippets) {
        SnippetPicker(language: snippetLanguage(file.path)) { entry.view.insert(snippet: $0) }
      }
      .alert("Go to line", isPresented: $jumping) {
        TextField("Line", text: $line).keyboardType(.numberPad)
        Button("Go") {
          if let number = Int(line), number > 0 { entry.view.reveal(TextPlace(line: number - 1, column: 0)) }
        }
        Button("Cancel", role: .cancel) {}
      }
      .confirmationDialog("Discard your changes to \(file.name)?", isPresented: $discarding, titleVisibility: .visible) {
        Button("Discard changes", role: .destructive) { editor.revert() }
      }
  }

  @ViewBuilder private var content: some View {
    if let buffer = editor.buffer, buffer.kind == .image, let data = buffer.data, !editor.isDirty {
      PicturePreview(data: data)
    } else if let buffer = editor.buffer, buffer.kind == .binary, let data = buffer.data, !editor.isDirty {
      BytesPreview(data: data, offset: buffer.offset ?? 0).safeAreaInset(edge: .bottom) { pages(buffer) }
    } else if editor.isEditable {
      if rendered, let rendering {
        RenderedView(rendering: rendering, text: editor.text)
      } else {
        code(editor.text, editable: true)
      }
    } else if let buffer = editor.buffer, let text = buffer.text {
      code(text, editable: false).safeAreaInset(edge: .bottom) { pages(buffer) }
    } else if let problem = editor.problem {
      ContentUnavailableView("Not available", systemImage: "exclamationmark.triangle", description: Text(problem))
    } else {
      ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
    }
  }

  private func code(_ text: String, editable: Bool) -> some View {
    CodeText(view: entry.view, text: text, replaced: editor.replaced, editable: editable, undoable: editor.isDirty)
      .onAppear {
        entry.view.indent = editor.indent
        guard !entry.placed else { return }
        entry.placed = true
        Task { entry.view.scroll(toLine: model.navigation.line(of: file) ?? 0) }
      }
      .onChange(of: editor.indent) { entry.view.indent = editor.indent }
  }

  @ViewBuilder private func pages(_ buffer: FileBuffer) -> some View {
    if let page = buffer.page, let count = buffer.pages, count > 1 {
      HStack {
        Button("Previous part", systemImage: "chevron.left") { Task { await editor.turn(to: page - 1) } }.disabled(page == 0)
        Spacer()
        Text("Part \(page + 1) of \(count), read only").font(.footnote)
        Spacer()
        Button("Next part", systemImage: "chevron.right") { Task { await editor.turn(to: page + 1) } }.disabled(page + 1 >= count)
      }
      .labelStyle(.iconOnly)
      .padding()
      .background(.bar)
    }
  }

  @ViewBuilder private var banners: some View {
    VStack(spacing: 0) {
      if editor.conflict != nil {
        banner(String(localized: "Changed on your computer. Nothing was overwritten."), "exclamationmark.triangle") {
          Button("Resolve…") { resolving = true }
        }
      } else if editor.desktopOffer != nil {
        banner(String(localized: "Your computer has unsaved changes to this file."), "desktopcomputer") {
          Button("Use them") { editor.useDesktop() }
        }
      }
      if let problem = editor.problem, editor.buffer != nil || editor.isDirty {
        banner(problem, "wifi.exclamationmark") {}
      }
      if editor.draft?.marked == true && hasMergeMarkers(editor.text) {
        banner(String(localized: "Decide the marked places, then save."), "arrow.triangle.merge") {}
      }
    }
  }

  private func banner(_ text: String, _ icon: String, @ViewBuilder action: () -> some View) -> some View {
    HStack {
      Label(text, systemImage: icon).font(.footnote)
      Spacer()
      action().font(.footnote.bold())
    }
    .padding(.horizontal)
    .padding(.vertical, 6)
    .background(.orange.opacity(0.15))
  }

  @ToolbarContentBuilder private var actions: some ToolbarContent {
    ToolbarItemGroup(placement: .topBarTrailing) {
      if editor.isEditable && rendering != nil {
        Button(rendered ? "Show source" : "Show preview", systemImage: rendered ? "chevron.left.forwardslash.chevron.right" : "eye") {
          rendered.toggle()
        }
      }
      if editor.isEditable {
        if editor.saving {
          ProgressView()
        } else {
          Button("Save", systemImage: "square.and.arrow.down") { Task { await editor.save() } }
            .keyboardShortcut("s")
            .disabled(!editor.canSave)
        }
      }
      Menu("More", systemImage: "ellipsis.circle") {
        Button("Find", systemImage: "magnifyingglass") {
          rendered = false
          entry.view.find()
        }
        Button("Fold all", systemImage: "arrow.down.right.and.arrow.up.left") { entry.view.foldAll() }
        Button("Unfold all", systemImage: "arrow.up.left.and.arrow.down.right") { entry.view.unfoldAll() }
        Button("Go to line…", systemImage: "arrow.down.to.line") {
          rendered = false
          line = ""
          jumping = true
        }
        if session.supports(.snippets) && editor.isEditable {
          Button("Insert snippet…", systemImage: "curlybraces.square") {
            rendered = false
            snippets = true
          }
        }
        if session.supports(.debug), case .project(let project) = file.place {
          Button("Toggle breakpoint on this line", systemImage: "circle.fill") {
            let line = entry.view.cursor.line
            Task { await session.perform(.tool(.debug(project: project, .breakpoint(file: file.path, line: line)))) }
          }
        }
        Button("History…", systemImage: "clock.arrow.circlepath") { history = true }
        if editor.isDirty {
          Button("Discard changes…", systemImage: "trash", role: .destructive) { discarding = true }
        }
      }
    }
  }

  private struct Reading: Equatable {
    let phase: ScenePhase
    let reload: Int
  }

  private func keep() {
    editor.keep()
    if entry.placed {
      model.navigation.setLine(entry.view.topLine, of: file)
      model.keepNavigation()
    }
  }
}

/// The phone's text beside what the computer has, and the ways to go on.
private struct ConflictSheet: View {
  let editor: FileEditor

  @Environment(\.dismiss) private var dismiss
  @State private var side = Side.phone

  private enum Side: String, CaseIterable {
    case phone = "Phone"
    case disk = "Saved"
    case desktop = "Unsaved"

    /// The words shown for the choice.
    var title: String {
      switch self {
      case .phone: String(localized: "Phone")
      case .disk: String(localized: "Saved")
      case .desktop: String(localized: "Unsaved")
      }
    }
  }

  var body: some View {
    NavigationStack {
      VStack {
        if let conflict = editor.conflict {
          Picker("Version", selection: $side) {
            ForEach(Side.allCases.filter { $0 != .desktop || conflict.desktop != nil }, id: \.self) { Text($0.title).tag($0) }
          }
          .pickerStyle(.segmented)
          .padding(.horizontal)
          ScrollView {
            Text(shown(conflict)).font(.caption.monospaced()).textSelection(.enabled)
              .frame(maxWidth: .infinity, alignment: .leading).padding()
          }
          VStack(spacing: 8) {
            if conflict.disk != nil || conflict.desktop != nil {
              choice(String(localized: "Merge both")) { editor.mergeBoth() }
            }
            choice(conflict.disk == nil ? String(localized: "Keep my text and make the file again") : String(localized: "Keep my text")) { editor.keepMine() }
            if conflict.desktop != nil {
              choice(String(localized: "Use the computer's unsaved text")) { editor.useDesktop() }
            }
            choice(String(localized: "Discard my changes"), role: .destructive) { editor.revert() }
            Text("The computer's file changes only when you save.").font(.footnote).foregroundStyle(.secondary)
          }
          .padding()
        }
      }
      .themedScreen()
      .navigationTitle("Resolve")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("Later") { dismiss() } }
      }
    }
  }

  private func shown(_ conflict: FileEditor.Conflict) -> String {
    switch side {
    case .phone: editor.text
    case .disk: conflict.disk?.text ?? String(localized: "The file was deleted or can no longer be edited.")
    case .desktop: conflict.desktop?.text ?? ""
    }
  }

  private func choice(_ title: String, role: ButtonRole? = nil, _ act: @escaping () -> Void) -> some View {
    Button(role: role) {
      act()
      dismiss()
    } label: {
      Text(title).frame(maxWidth: .infinity)
    }
    .buttonStyle(.bordered)
  }
}

/// The versions the computer's saves replaced, to read and to put back.
private struct HistorySheet: View {
  let editor: FileEditor

  @Environment(\.dismiss) private var dismiss
  @State private var versions: [FileVersions.Version]?
  @State private var problem: String?

  var body: some View {
    NavigationStack {
      List {
        if let problem {
          Label(problem, systemImage: "wifi.exclamationmark").foregroundStyle(.orange)
        }
        if let versions {
          if versions.isEmpty {
            Text("No earlier versions yet. Saving keeps what it replaces.").foregroundStyle(.secondary)
          }
          ForEach(versions) { version in
            NavigationLink {
              VersionView(editor: editor, version: version) { dismiss() }
            } label: {
              LabeledContent(
                version.date.formatted(date: .abbreviated, time: .standard),
                value: version.size.formatted(.byteCount(style: .file)))
            }
          }
        } else if problem == nil {
          ProgressView()
        }
      }
      .themedScreen()
      .navigationTitle("History")
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } }
      }
      .task {
        do { versions = try await editor.versions() } catch { problem = error.localizedDescription }
      }
    }
  }
}

private struct VersionView: View {
  let editor: FileEditor
  let version: FileVersions.Version
  let restored: () -> Void

  @State private var text: String?
  @State private var problem: String?

  var body: some View {
    ScrollView {
      Text(text ?? problem ?? String(localized: "Loading…")).font(.caption.monospaced()).textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading).padding()
    }
    .themedScreen()
    .navigationTitle(version.date.formatted(date: .omitted, time: .shortened))
    .toolbar {
      Button("Restore") {
        if let text { editor.restore(text) }
        restored()
      }
      .disabled(text == nil || !editor.isEditable)
    }
    .task {
      do { text = try await editor.version(version.saved) } catch { problem = error.localizedDescription }
    }
  }
}

/// The files with changes that are only on the phone, reachable also while the computer is not.
struct DraftsButton: ViewModifier {
  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @State private var drafts: [Draft] = []

  func body(content: Content) -> some View {
    content
      .toolbar {
        if !drafts.isEmpty {
          ToolbarItem(placement: .topBarLeading) {
            Menu("Unsaved files", systemImage: "pencil.circle") {
              ForEach(drafts, id: \.file) { draft in
                Button(draft.file.path) { model.navigation.selections.file = draft.file }
              }
            }
          }
        }
      }
      .onChange(of: model.navigation.selections.file, initial: true) { read() }
      .onChange(of: model.navigation.destination) { read() }
  }

  private func read() {
    drafts = DraftStore(root: draftsFolder, pin: session.pairing.pin).all()
  }
}

/// The name the computer's snippet files give the language of a path.
private func snippetLanguage(_ path: String) -> String {
  switch (path as NSString).pathExtension.lowercased() {
  case "rs": "rust"
  case "js", "mjs", "cjs": "javascript"
  case "jsx": "javascriptreact"
  case "ts": "typescript"
  case "tsx": "typescriptreact"
  case "py": "python"
  case "go": "go"
  case "md": "markdown"
  case let other: other
  }
}
