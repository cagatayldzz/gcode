import RemoteCore
import SwiftUI

/// The pickers of what a new conversation is started with, as rows of a form.
struct StartChoiceSection: View {
  let options: StartOptions
  @Binding var choice: StartChoice

  var body: some View {
    let assistant = options.assistant(choice.assistant)
    Section {
      // Another assistant starts from its own settings, since models and modes belong to one.
      Picker("Assistant", selection: Binding(get: { choice.assistant }, set: { choice = options.assistant($0)?.defaults ?? choice })) {
        ForEach(options.assistants) { one in
          Text(one.disabled == nil ? one.name : String(localized: "\(one.name) (unavailable)")).tag(one.id)
        }
      }
      if let assistant {
        if assistant.accounts.count > 1 {
          Picker("Account", selection: $choice.account) {
            ForEach(assistant.accounts) { Text($0.name).tag($0.id) }
          }
        }
        if !assistant.models.isEmpty {
          Picker("Model", selection: Binding(get: { choice.model }, set: { choice = options.choice(choice, model: $0) })) {
            Text("Assistant's default").tag(String?.none)
            ForEach(assistant.models) { Text($0.title).tag(String?.some($0.name)) }
          }
        }
        if !assistant.efforts(for: choice.model).isEmpty {
          Picker("Reasoning", selection: $choice.effort) {
            Text("Assistant's default").tag(String?.none)
            ForEach(assistant.efforts(for: choice.model), id: \.self) { Text($0).tag(String?.some($0)) }
          }
        }
        if !assistant.modes.isEmpty {
          Picker("Permissions", selection: $choice.mode) {
            Text("Assistant's default").tag(String?.none)
            ForEach(assistant.modes) { one in
              Text(one.disabled == nil ? one.title : String(localized: "\(one.title) (unavailable)")).tag(String?.some(one.name))
            }
          }
        }
      }
    } header: {
      Text("Run with")
    } footer: {
      // The reason it cannot start comes before what the mode allows.
      if let problem = options.problem(with: choice) {
        Label(problem, systemImage: "exclamationmark.triangle")
      } else if let mode = assistant?.modes.first(where: { $0.name == choice.mode }) {
        Text(mode.description)
      }
    }
  }
}
