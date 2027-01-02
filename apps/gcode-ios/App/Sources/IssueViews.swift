import RemoteCore
import SwiftUI

/// The repositories of the computer's projects with the services connected there; each leads to its issues.
struct IssueRepositoriesView: View {
  /// The project that is open, which is listed first.
  let project: String?

  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
      RemoteContent(request: .tracker(.repositories)) { (answer: IssueRepositories) in
        List {
          Section("Repositories") {
            if answer.repositories.isEmpty {
              Text("No project has a repository that a connected account serves. Connect accounts on your computer.")
                .foregroundStyle(.secondary)
            }
            // The open project's first, the rest as the computer lists them.
            ForEach(answer.repositories.filter { $0.project == project } + answer.repositories.filter { $0.project != project }) {
              repository in
              NavigationLink {
                IssueListView(project: repository.project, close: { dismiss() })
              } label: {
                VStack(alignment: .leading) {
                  Text(repository.name)
                  Text("\(repository.service) · \(repository.repository)").font(.caption).foregroundStyle(.secondary)
                }
              }
            }
          }
          if !answer.providers.isEmpty {
            Section("Connected services") {
              ForEach(answer.providers, id: \.self) { Text("\($0.service) · \($0.host)") }
            }
          }
        }
      }
      .themedScreen()
      .navigationTitle("Issues")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } }
      }
    }
  }
}

/// The issues of one repository, searched on the computer and loaded a page at a time.
private struct IssueListView: View {
  let project: String
  /// Closes the whole sheet.
  let close: () -> Void

  @Environment(Session.self) private var session
  @State private var state = "open"
  @State private var typed = ""
  @State private var search = ""
  @State private var pages = 1
  @State private var composing = false
  /// Raised after something changed, so that the list is read again.
  @State private var generation = 0
  /// What the last answer said, for the toolbar.
  @State private var writable = false
  @State private var noun = "issue"

  var body: some View {
    VStack(spacing: 0) {
      Picker("State", selection: $state) {
        Text("Open").tag("open")
        Text("Closed").tag("closed")
        Text("All").tag("all")
      }
      .pickerStyle(.segmented)
      .padding(.horizontal)
      RemoteContent(request: .tracker(.list(project: project, state: state, search: search, pages: pages))) { (list: IssueList) in
        List {
          Section(list.repository) {
            if list.write == false {
              Label("Read only: the account on your computer may not change \(nounWords(list.noun)) here.", systemImage: "lock")
                .font(.footnote)
            }
            if list.issues.isEmpty { Text("No matching \(nounWords(list.noun))").foregroundStyle(.secondary) }
            ForEach(list.issues) { issue in
              NavigationLink {
                IssueView(project: project, number: issue.number, close: close) { generation += 1 }
              } label: {
                VStack(alignment: .leading) {
                  Text("#\(issue.number) \(issue.title)")
                  Text(detail(of: issue)).font(.caption).foregroundStyle(.secondary)
                }
              }
            }
            if list.more { Button("Load more") { pages += 1 } }
            if list.incomplete {
              Text("Only the newest were searched; older ones are on the service.").font(.footnote).foregroundStyle(.secondary)
            }
          }
        }
        .onChange(of: list, initial: true) { (writable, noun) = (list.write != false, list.noun) }
      }
      .id("\(state) \(search) \(pages) \(generation)")
    }
    .themedScreen()
    .navigationTitle(nounWords(noun).capitalized(with: .current))
    .navigationBarTitleDisplayMode(.inline)
    .searchable(text: $typed, prompt: "Words, label:, author:")
    // Each search reads the service, so it starts when asked for and not at every key.
    .onSubmit(of: .search) { (search, pages) = (typed, 1) }
    .onChange(of: typed) { if typed.isEmpty { (search, pages) = ("", 1) } }
    .onChange(of: state) { pages = 1 }
    .toolbar {
      if writable && session.supports(.createIssue) {
        ToolbarItem(placement: .primaryAction) { Button("New \(nounWord(noun))", systemImage: "plus") { composing = true } }
      }
    }
    .sheet(isPresented: $composing, onDismiss: { generation += 1 }) { NewIssueView(project: project, noun: noun) }
  }

  private func detail(of issue: IssueList.Line) -> String {
    ([issue.open ? String(localized: "open") : String(localized: "closed"), issue.author] + issue.labels).filter { !$0.isEmpty }.joined(separator: " · ")
  }
}

/// One issue: its text and comments, what can be changed, and starting an assistant on it.
private struct IssueView: View {
  let project: String
  let number: Int
  /// Closes the whole sheet.
  let close: () -> Void
  /// Says that the list is out of date.
  let changed: () -> Void

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  /// Kept here, so that reading again or a failed send loses nothing that was typed.
  @State private var comment = ""
  @State private var confirmingComment = false
  /// Whether the issue is to be open, while the user is asked.
  @State private var confirmingState: Bool?
  @State private var editing: IssueDetail?
  @State private var starting = false
  @State private var sending = false
  @State private var notice: String?
  @State private var generation = 0

  var body: some View {
    RemoteContent(request: .tracker(.show(project: project, number: number))) { (detail: IssueDetail) in
      list(detail)
    }
    .id(generation)
    .themedScreen()
    .navigationTitle("#\(number)")
    .navigationBarTitleDisplayMode(.inline)
    .sheet(item: $editing, onDismiss: reread) { EditIssueView(project: project, detail: $0) }
    .sheet(isPresented: $starting) {
      NewThreadView(preselected: project) { thread in
        close()
        model.navigation.open(.thread(thread))
      }
    }
  }

  private func list(_ detail: IssueDetail) -> some View {
    let issue = detail.issue
    let writable = detail.write != false
    return List {
      Section {
        Text(issue.title).font(.headline)
        Text(facts(of: issue)).font(.caption).foregroundStyle(.secondary)
        if let notice { Text(notice).foregroundStyle(.orange) }
        if !issue.body.isEmpty { Text(issue.body).textSelection(.enabled) }
        if issue.bodyTruncated { Text("The rest of the text is on the service.").font(.footnote).foregroundStyle(.secondary) }
        if let url = URL(string: issue.url), url.scheme == "https" { Link("Open in browser", destination: url) }
      }
      if session.supports(.start) {
        Section {
          Button("Start a task", systemImage: "sparkles") {
            // The words are only put into the new conversation; the user sends them.
            model.navigation.setNewDraft(issueDraft(task: detail.task, existing: model.navigation.newDraft(in: project)), in: project)
            starting = true
          }
        }
      }
      Section("Comments") {
        if detail.truncated { Text("Older comments are on the service.").font(.footnote).foregroundStyle(.secondary) }
        if detail.comments.isEmpty { Text("No comments yet").foregroundStyle(.secondary) }
        ForEach(detail.comments) { comment in
          VStack(alignment: .leading) {
            Text("\(comment.author) · \(comment.created.prefix(10))").font(.caption).foregroundStyle(.secondary)
            Text(comment.body).textSelection(.enabled)
          }
        }
      }
      if !writable {
        Label("Read only: the account on your computer may not change \(nounWords(detail.noun)) here.", systemImage: "lock").font(.footnote)
      } else {
        changes(detail)
      }
    }
    .confirmationDialog(
      "Post this comment? Everyone who can see the \(nounWord(detail.noun)) can read it.", isPresented: $confirmingComment,
      titleVisibility: .visible
    ) {
      Button("Post comment") { Task { await post() } }
    }
    .confirmationDialog(
      confirmingState == true ? "Reopen this \(nounWord(detail.noun))?" : "Close this \(nounWord(detail.noun))?",
      isPresented: Binding(get: { confirmingState != nil }, set: { if !$0 { confirmingState = nil } }), titleVisibility: .visible,
      presenting: confirmingState
    ) { open in
      if open {
        Button("Reopen") { Task { await set(open: true, reason: nil) } }
      } else if detail.closeReasons {
        Button("Close as completed") { Task { await set(open: false, reason: "completed") } }
        Button("Close as not planned") { Task { await set(open: false, reason: String(localized: "not planned")) } }
        Button("Close as duplicate") { Task { await set(open: false, reason: "duplicate") } }
      } else {
        Button("Close") { Task { await set(open: false, reason: nil) } }
      }
    }
  }

  @ViewBuilder private func changes(_ detail: IssueDetail) -> some View {
    if session.supports(.commentIssue) {
      Section("Your comment") {
        TextField("Comment", text: $comment, axis: .vertical).lineLimit(2...10)
        Button("Post comment") { confirmingComment = true }
          .disabled(sending || comment.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
      }
    }
    Section {
      if session.supports(.editIssue) { Button("Edit") { editing = detail }.disabled(sending) }
      if session.supports(.setIssueState) {
        Button(detail.issue.open ? "Close \(nounWord(detail.noun))" : "Reopen \(nounWord(detail.noun))") { confirmingState = !detail.issue.open }
          .disabled(sending)
      }
    }
  }

  private func facts(of issue: IssueDetail.Issue) -> String {
    let state = issue.open ? String(localized: "open") : issue.reason.isEmpty ? String(localized: "closed") : String(localized: "closed (\(issue.reason.replacingOccurrences(of: "_", with: " ")))")
    let parts = [state, issue.kind, issue.author, issue.milestone, issue.locked ? String(localized: "locked") : ""] + issue.labels
    let assigned = issue.assignees.isEmpty ? [] : [String(localized: "assigned to \(issue.assignees.joined(separator: ", "))")]
    return (parts + assigned).filter { !$0.isEmpty }.joined(separator: " · ")
  }

  private func reread() {
    generation += 1
    changed()
  }

  private func post() async {
    let text = comment
    await send(.comment(project: project, number: number, text: text), done: String(localized: "The comment was posted.")) {
      // Only what was posted is taken out; words written meanwhile stay.
      if comment == text { comment = "" }
    }
  }

  private func set(open: Bool, reason: String?) async {
    await send(
      .setState(project: project, number: number, open: open, reason: reason), done: open ? String(localized: "It was reopened.") : String(localized: "It was closed."))
  }

  private func send(_ request: IssueRequest, done: String, then: () -> Void = {}) async {
    sending = true
    defer { sending = false }
    do {
      _ = try await session.read(.tracker(request), as: Nothing.self)
      then()
      notice = done
    } catch {
      notice = error.localizedDescription
    }
    // Read again either way: after a lost answer the service shows what happened.
    reread()
  }
}

extension IssueDetail: @retroactive Identifiable {
  public var id: Int { issue.number }
}

/// Changes the title, text and labels of an issue. Only what was changed is sent.
private struct EditIssueView: View {
  let project: String
  /// The issue as it was when editing began; the computer refuses when it changed since.
  let detail: IssueDetail

  @Environment(\.dismiss) private var dismiss
  @Environment(Session.self) private var session
  @State private var title = ""
  @State private var text = ""
  @State private var labels = ""
  @State private var sending = false
  @State private var problem: String?

  var body: some View {
    NavigationStack {
      Form {
        if let problem { Text(problem).foregroundStyle(.orange) }
        TextField("Title", text: $title, axis: .vertical)
        if detail.issue.bodyTruncated {
          Text("The text is too long to be changed here.").foregroundStyle(.secondary)
        } else {
          TextField("Description", text: $text, axis: .vertical).lineLimit(5...20)
          if detail.noun == "work item" {
            Text("Changing the description of a work item replaces its formatting with plain text.")
              .font(.footnote).foregroundStyle(.secondary)
          }
        }
        TextField("Labels, separated by commas", text: $labels).textInputAutocapitalization(.never)
      }
      .themedScreen()
      .navigationTitle("Edit #\(detail.issue.number)")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
        ToolbarItem(placement: .confirmationAction) {
          Button("Save") { Task { await save() } }
            .disabled(sending || title.trimmingCharacters(in: .whitespaces).isEmpty)
        }
      }
      .onAppear {
        (title, text, labels) = (detail.issue.title, detail.issue.body, detail.issue.labels.joined(separator: ", "))
      }
    }
  }

  private func save() async {
    sending = true
    defer { sending = false }
    let wanted = issueLabels(labels)
    do {
      _ = try await session.read(
        .tracker(
          .edit(
            project: project, number: detail.issue.number, seen: detail.revision,
            title: title == detail.issue.title ? nil : title,
            body: detail.issue.bodyTruncated || text == detail.issue.body ? nil : text,
            labels: wanted == detail.issue.labels ? nil : wanted)),
        as: Nothing.self)
      dismiss()
    } catch {
      problem = error.localizedDescription
    }
  }
}

/// A new issue. What was typed stays on screen until the computer has taken it.
private struct NewIssueView: View {
  let project: String
  let noun: String

  @Environment(\.dismiss) private var dismiss
  @Environment(Session.self) private var session
  @State private var title = ""
  @State private var text = ""
  @State private var labels = ""
  @State private var confirming = false
  @State private var sending = false
  @State private var problem: String?

  var body: some View {
    NavigationStack {
      Form {
        if let problem { Text(problem).foregroundStyle(.orange) }
        TextField("Title", text: $title, axis: .vertical)
        TextField("Description", text: $text, axis: .vertical).lineLimit(5...20)
        TextField("Labels, separated by commas", text: $labels).textInputAutocapitalization(.never)
      }
      .themedScreen()
      .navigationTitle("New \(nounWord(noun))")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
        ToolbarItem(placement: .confirmationAction) {
          Button("Create") { confirming = true }.disabled(sending || title.trimmingCharacters(in: .whitespaces).isEmpty)
        }
      }
      .confirmationDialog("Open this \(nounWord(noun))?", isPresented: $confirming, titleVisibility: .visible) {
        Button("Open \(nounWord(noun))") { Task { await create() } }
      }
    }
  }

  private func create() async {
    sending = true
    defer { sending = false }
    do {
      _ = try await session.read(
        .tracker(.create(project: project, title: title, body: text, labels: issueLabels(labels))), as: Nothing.self)
      dismiss()
    } catch {
      problem = error.localizedDescription
    }
  }
}

/// Opens the issues of the computer's repositories.
struct IssuesButton: ViewModifier {
  let project: String?

  @Environment(Session.self) private var session
  @State private var shown = false

  func body(content: Content) -> some View {
    content
      .toolbar {
        if session.supports(.repositories) {
          ToolbarItem(placement: .topBarTrailing) {
            Button("Issues", systemImage: "smallcircle.filled.circle") { shown = true }
          }
        }
      }
      .sheet(isPresented: $shown) { IssueRepositoriesView(project: project) }
  }
}

/// One item of the hosting service in the phone's language, from the English word the computer sends.
private func nounWord(_ noun: String) -> String {
  switch noun {
  case "issue": String(localized: "issue")
  case "pull request": String(localized: "pull request")
  case "work item": String(localized: "work item")
  default: noun
  }
}

/// Several of them.
private func nounWords(_ noun: String) -> String {
  switch noun {
  case "issue": String(localized: "issues")
  case "pull request": String(localized: "pull requests")
  case "work item": String(localized: "work items")
  default: noun + "s"
  }
}
