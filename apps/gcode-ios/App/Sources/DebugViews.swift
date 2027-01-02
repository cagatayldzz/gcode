import RemoteCore
import SwiftUI

/// How often a session is looked at.
private let lookEvery = Duration.seconds(1)

/// The debugger of the computer: the same session as in its window, with its controls, stack, variables and output.
struct DebugView: View {
  let project: String

  @Environment(Session.self) private var session

  var body: some View {
    RemoteContent(request: .tool(.debug(project: project, .look)), every: lookEvery) { (state: DebugState) in
      List {
        Section {
          LabeledContent("Status", value: describe(state))
          if let reason = state.reason { Text(reason).foregroundStyle(.secondary) }
          if state.status != "idle" { controls(state) }
        }
        if !state.frames.isEmpty {
          Section("Call stack") {
            ForEach(state.frames) { frame in
              Button {
                send(.select(frame: frame.id))
              } label: {
                HStack {
                  VStack(alignment: .leading) {
                    Text(frame.name).font(.callout.monospaced()).lineLimit(2)
                    if let file = frame.file { Text("\(file):\(frame.line + 1)").font(.caption).foregroundStyle(.secondary) }
                  }
                  Spacer()
                  if state.selected == frame.id { Image(systemName: "checkmark").accessibilityLabel("Selected frame") }
                }
              }
              .tint(.primary)
            }
          }
        }
        if !state.rows.isEmpty {
          Section("Variables") {
            ForEach(state.rows) { row in variable(row) }
          }
        }
        if !state.breakpoints.isEmpty {
          Section("Breakpoints") {
            ForEach(state.breakpoints, id: \.self) { mark in
              Text("\(mark.file):\(mark.line + 1)").font(.callout.monospaced())
                .swipeActions {
                  Button("Remove", role: .destructive) { send(.breakpoint(file: mark.file, line: mark.line)) }
                }
            }
          }
        }
        if !state.output.isEmpty {
          Section("Output") { Text(state.output).font(.caption.monospaced()).textSelection(.enabled) }
        }
      }
    }
    .themedScreen()
    .navigationTitle("Debugger")
    .navigationBarTitleDisplayMode(.inline)
    .failureAlert()
  }

  private func controls(_ state: DebugState) -> some View {
    let paused = state.status == "paused"
    return HStack {
      if state.status == "running" {
        Button("Pause", systemImage: "pause.fill") { send(.pause) }
      } else {
        Button("Continue", systemImage: "play.fill") { send(.resume) }.disabled(!paused)
      }
      Spacer()
      Button("Step over", systemImage: "arrow.turn.up.right") { send(.stepOver) }.disabled(!paused)
      Spacer()
      Button("Step into", systemImage: "arrow.down.to.line") { send(.stepInto) }.disabled(!paused)
      Spacer()
      Button("Step out", systemImage: "arrow.up.to.line") { send(.stepOut) }.disabled(!paused)
      Spacer()
      Button("Stop", systemImage: "stop.fill", role: .destructive) { send(.stop) }
    }
    .labelStyle(.iconOnly)
    .buttonStyle(.borderless)
  }

  private func variable(_ row: DebugState.Row) -> some View {
    Button {
      if row.expandable { send(.toggle(key: row.key)) }
    } label: {
      HStack(alignment: .firstTextBaseline) {
        Image(systemName: row.open ? "chevron.down" : "chevron.right").opacity(row.expandable ? 1 : 0).font(.caption)
        Text(row.name).font(.callout.monospaced())
        if let value = row.value { Text(value).font(.callout.monospaced()).foregroundStyle(.secondary).lineLimit(3) }
      }
      .padding(.leading, CGFloat(row.depth) * 12)
    }
    .tint(.primary)
  }

  private func describe(_ state: DebugState) -> String {
    switch state.status {
    case "preparing": String(localized: "Building")
    case "running": String(localized: "Running")
    case "paused": String(localized: "Paused")
    case "ended": String(localized: "Ended")
    default: String(localized: "Not debugging")
    }
  }

  private func send(_ command: DebugCommand) {
    Task { await session.perform(.tool(.debug(project: project, command))) }
  }
}
