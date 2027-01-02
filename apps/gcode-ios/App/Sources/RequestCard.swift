import RemoteCore
import SwiftUI

/// What the assistant waits for: a permission, a plan or answers.
struct RequestCard: View {
  let thread: String
  let request: PendingRequest
  /// Looks at the conversation again once something was sent.
  let answered: () async -> Void

  @Environment(Session.self) private var session
  @State private var sending = false
  /// The picked options and the typed words of each question, by its position.
  @State private var picked: [Int: Set<String>] = [:]
  @State private var words: [Int: String] = [:]
  /// The whole input of a request that arrived cut off, and how fetching it went.
  @State private var loaded: FullInput?
  @State private var loading = false
  @State private var loadProblem: String?

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      switch request.kind {
      case .permission: permission
      case .plan: plan
      case .question: questions
      }
    }
    .disabled(sending)
    .controlSize(.large)
    .buttonBorderShape(.capsule)
    .card(padding: 16)
    // The orange edge tells that the assistant waits.
    .overlay(RoundedRectangle(cornerRadius: Look.cardRadius, style: .continuous).strokeBorder(.orange, lineWidth: 1.5))
  }

  @ViewBuilder
  private var permission: some View {
    Label("Allow \(request.tool)?", systemImage: "lock.shield").font(.headline)
    // Only a line that names the operation; the input below is what is agreed to.
    CodeBlock(request.summary)
    input
    unanswerable
    if session.supports(.answer) {
      HStack {
        Button("Allow") { decide(.allow) }.buttonStyle(.borderedProminent).disabled(approval == nil)
        Button("Always") { decide(.always) }.buttonStyle(.bordered).disabled(approval == nil)
        Spacer()
        // Never waits for the input: refusing is safe without having read it.
        Button("Deny", role: .destructive) { decide(.deny) }.buttonStyle(.bordered)
      }
    } else {
      UnsupportedNote(String(localized: "answer a permission request"))
    }
  }

  @ViewBuilder
  private var plan: some View {
    Label("Plan", systemImage: "list.bullet.clipboard").font(.headline)
    MarkdownText(request.plan)
    unanswerable
    if session.supports(.answer) {
      HStack {
        Button("Go ahead") { decide(.allow) }.buttonStyle(.borderedProminent).disabled(approval == nil)
        Spacer()
        Button("Keep planning", role: .destructive) { decide(.deny) }.buttonStyle(.bordered)
      }
    } else {
      UnsupportedNote(String(localized: "answer a plan"))
    }
  }

  /// The revision Allow would name; nil while the request is not wholly on screen.
  private var approval: String? { request.approvalRevision(loaded: loaded) }

  /// The input of a permission request: whole, or marked as cut with the way to get the rest.
  @ViewBuilder
  private var input: some View {
    if request.isComplete {
      DisclosureGroup("Details") { CodeBlock(request.detail) }.font(.subheadline)
    } else if let whole = request.wholeInput(loaded: loaded) {
      // Wrapped and in pieces, since one very large text may not be drawn at all.
      VStack(alignment: .leading, spacing: 0) {
        ForEach(Array(pieces(of: whole).enumerated()), id: \.offset) { _, piece in
          Text(piece.last?.isNewline == true ? String(piece.dropLast()) : piece)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
      }
      .font(.footnote.monospaced())
      .textSelection(.enabled)
      .padding(8)
      .background(.background.secondary, in: RoundedRectangle(cornerRadius: 8))
    } else {
      CodeBlock(request.detail)
      Label("Incomplete: only the start of the input is shown.", systemImage: "exclamationmark.triangle.fill")
        .font(.subheadline)
        .foregroundStyle(.orange)
      if let loadProblem {
        Text(loadProblem).font(.subheadline).foregroundStyle(.red)
      }
      if !request.needsComputer && request.isAnswerable && session.supports(.input) {
        Button(loading ? "Loading…" : "Show the whole input") { load() }
          .buttonStyle(.bordered)
          .disabled(loading)
      }
    }
  }

  /// Why this request cannot be agreed to from the phone at all.
  @ViewBuilder
  private var unanswerable: some View {
    if request.needsComputer {
      Text("Too long to review here. Allow it on your computer, or deny it.").font(.subheadline)
    } else if !request.isAnswerable {
      Text("Update the app on your computer to allow this from here.").font(.subheadline)
    }
  }

  @ViewBuilder
  private var questions: some View {
    ForEach(Array(request.questions.enumerated()), id: \.offset) { index, question in
      Text(question.text).font(.headline)
      ForEach(question.options, id: \.self) { option in
        Button {
          pick(option.label, of: index, several: question.several)
        } label: {
          HStack(alignment: .top) {
            Image(systemName: picked[index]?.contains(option.label) == true ? "checkmark.circle.fill" : "circle")
            VStack(alignment: .leading) {
              Text(option.label).foregroundStyle(.primary)
              if !option.description.isEmpty {
                Text(option.description).font(.footnote).foregroundStyle(.secondary)
              }
            }
          }
          .frame(maxWidth: .infinity, alignment: .leading)
          .multilineTextAlignment(.leading)
        }
        .buttonStyle(.plain)
      }
      TextField("Or answer in words", text: Binding(get: { words[index] ?? "" }, set: { words[index] = $0 }), axis: .vertical)
        .textFieldStyle(.roundedBorder)
    }
    HStack {
      if session.supports(.reply) {
        Button("Send answer") { reply() }
          .buttonStyle(.borderedProminent)
          .disabled(answers.count < request.questions.count)
      }
      Spacer()
      // Dismissing is a decision, which is another capability than answering the questions.
      if session.supports(.answer) {
        Button("Dismiss", role: .destructive) { decide(.deny) }
          .buttonStyle(.bordered)
      }
    }
    if !session.supports(.reply) {
      UnsupportedNote(String(localized: "answer questions"))
    }
  }

  /// Typed words win over picked options.
  private var answers: [(question: String, answer: String)] {
    request.questions.enumerated().compactMap { index, question in
      let typed = (words[index] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
      let chosen = question.options.map(\.label).filter { picked[index]?.contains($0) == true }.joined(separator: ", ")
      let answer = typed.isEmpty ? chosen : typed
      return answer.isEmpty ? nil : (question.text, answer)
    }
  }

  private func pick(_ label: String, of question: Int, several: Bool) {
    var chosen = picked[question] ?? []
    if chosen.remove(label) == nil {
      if !several { chosen.removeAll() }
      chosen.insert(label)
    }
    picked[question] = chosen
  }

  private func load() {
    loading = true
    loadProblem = nil
    Task {
      do {
        loaded = try await session.input(thread: thread, request: request.id)
      } catch {
        loadProblem = error.localizedDescription
      }
      // The request may have been replaced meanwhile, which only a new look shows.
      await answered()
      loading = false
    }
  }

  private func decide(_ decision: Decision) {
    let revision = decision == .deny ? nil : approval
    guard decision == .deny || revision != nil else { return }
    send(.answer(thread: thread, request: request.id, decision: decision, revision: revision))
  }

  private func reply() {
    send(.reply(thread: thread, request: request.id, answers: answers))
  }

  private func send(_ message: Request) {
    sending = true
    Task {
      await session.perform(message)
      await answered()
      sending = false
    }
  }
}
