import RemoteCore
import SwiftUI

/// The buttons of the model and of the permission mode in the message box, as the computer's.
struct ComposerChoices: View {
  let thread: String
  let options: ComposerOptions
  /// Reads the choices again after one was made.
  let changed: () async -> Void

  @Environment(Session.self) private var session

  var body: some View {
    HStack(spacing: 6) {
      Menu {
        Picker("Model", selection: Binding(get: { options.model }, set: { send(options.choose(model: $0, thread: thread)) })) {
          Text("Assistant's default").tag(String?.none)
          ForEach(options.models) { Text($0.title).tag(String?.some($0.name)) }
        }
        if !options.levels.isEmpty {
          Picker("Reasoning", selection: Binding(get: { options.effort }, set: { choose(effort: $0, mode: options.mode) })) {
            Text("Assistant's default").tag(String?.none)
            ForEach(options.levels, id: \.self) { Text($0).tag(String?.some($0)) }
          }
        }
      } label: {
        chip {
          Text(options.modelTitle.isEmpty ? String(localized: "Model") : options.modelTitle).fontWeight(.semibold)
          if let effort = options.effort {
            Text(effort).foregroundStyle(.secondary)
          }
        }
      }
      if !options.modes.isEmpty {
        Menu {
          Picker("Permissions", selection: Binding(get: { options.mode }, set: { choose(effort: options.effort, mode: $0) })) {
            Text("Assistant's default").tag(String?.none)
            ForEach(options.modes) { mode in
              Text(mode.disabled == nil ? mode.title : String(localized: "\(mode.title) (unavailable)"))
                .tag(String?.some(mode.name))
                .selectionDisabled(mode.disabled != nil)
            }
          }
        } label: {
          chip {
            Image(systemName: "checkmark.shield")
            Text(options.modeTitle ?? String(localized: "Permissions"))
          }
        }
      }
    }
    .buttonStyle(.plain)
  }

  /// One button of the row: its words on a quiet ground, with the mark that it opens a list.
  private func chip(@ViewBuilder _ content: () -> some View) -> some View {
    HStack(spacing: 4) {
      content()
      Image(systemName: "chevron.down").font(.caption2).foregroundStyle(.secondary)
    }
    .font(.footnote)
    .lineLimit(1)
    .padding(.horizontal, 10)
    .padding(.vertical, 7)
    .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 8))
  }

  private func choose(effort: String?, mode: String?) {
    send(.choose(thread: thread, model: options.model, effort: effort, mode: mode))
  }

  private func send(_ request: Request) {
    Task {
      await session.perform(request)
      await changed()
    }
  }
}

/// The line under the message box: the branch and how much of the account's limits is used, as the computer's.
struct ComposerPlaces: View {
  let branch: String?
  let windows: [ComposerWindow]

  var body: some View {
    HStack(spacing: 10) {
      if let branch {
        Label(branch, systemImage: "arrow.triangle.branch").lineLimit(1).truncationMode(.middle)
      }
      if let first = windows.first {
        if branch != nil {
          Divider().frame(height: 12)
        }
        ProgressView(value: min(max(first.used, 0), 1)).frame(width: 56).tint(.primary)
        Text(windows.map { "\($0.title) (\($0.percent)%)" }.joined(separator: " - ")).lineLimit(1).layoutPriority(1)
      }
      Spacer(minLength: 0)
    }
    .font(.caption)
    .foregroundStyle(.secondary)
    .padding(.horizontal, 8)
  }
}
