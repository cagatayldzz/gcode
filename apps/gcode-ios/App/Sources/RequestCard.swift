import RemoteCore
import SwiftUI

/// What the assistant waits for: a permission, a plan or answers.
struct RequestCard: View {
  let thread: String
  let request: PendingRequest
  /// Looks at the conversation again once something was sent.
  let answered: () async -> Void

  @Environment(AppModel.self) private var model
  @State private var sending = false
  /// The picked options and the typed words of each question, by its position.
  @State private var picked: [Int: Set<String>] = [:]
  @State private var words: [Int: String] = [:]

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      switch request.kind {
      case .permission: permission
      case .plan: plan
      case .question: questions
      }
    }
    .disabled(sending)
    .padding()
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(.orange.opacity(0.12), in: RoundedRectangle(cornerRadius: 16))
  }

  @ViewBuilder
  private var permission: some View {
    Label("Allow \(request.tool)?", systemImage: "lock.shield").font(.headline)
    // All of it, since this is what is agreed to.
    CodeBlock(request.summary)
    DisclosureGroup("Details") { CodeBlock(request.detail) }.font(.footnote)
    HStack {
      Button("Allow") { decide(.allow) }.buttonStyle(.borderedProminent)
      Button("Always") { decide(.always) }.buttonStyle(.bordered)
      Spacer()
      Button("Deny", role: .destructive) { decide(.deny) }.buttonStyle(.bordered)
    }
  }

  @ViewBuilder
  private var plan: some View {
    Label("Plan", systemImage: "list.bullet.clipboard").font(.headline)
    MarkdownText(request.plan)
    HStack {
      Button("Go ahead") { decide(.allow) }.buttonStyle(.borderedProminent)
      Spacer()
      Button("Keep planning", role: .destructive) { decide(.deny) }.buttonStyle(.bordered)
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
                Text(option.description).font(.caption).foregroundStyle(.secondary)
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
      Button("Send answer") { reply() }
        .buttonStyle(.borderedProminent)
        .disabled(answers.count < request.questions.count)
      Spacer()
      Button("Dismiss", role: .destructive) { decide(.deny) }.buttonStyle(.bordered)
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

  private func decide(_ decision: Decision) {
    send(.answer(thread: thread, request: request.id, decision: decision))
  }

  private func reply() {
    send(.reply(thread: thread, request: request.id, answers: answers))
  }

  private func send(_ message: Request) {
    sending = true
    Task {
      await model.perform(message)
      await answered()
      sending = false
    }
  }
}
