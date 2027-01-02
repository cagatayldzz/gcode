import RemoteCore
import SwiftUI

/// A button that loads a page, showing that it does so and taking no second tap meanwhile.
struct LoadButton: View {
  private let title: String
  private let load: () async -> Void
  @State private var loading = false

  init(_ title: String, load: @escaping () async -> Void) {
    self.title = title
    self.load = load
  }

  var body: some View {
    Button {
      loading = true
      Task {
        await load()
        loading = false
      }
    } label: {
      HStack(spacing: 8) {
        if loading { ProgressView() }
        Text(title)
      }
      .frame(maxWidth: .infinity)
    }
    .font(.footnote)
    .disabled(loading)
  }
}

/// Offers the whole output of a tool step that was sent cut off.
struct FullOutputButton: View {
  let thread: String
  let item: Item
  @State private var shown = false

  var body: some View {
    Button("Show all of the output") { shown = true }
      .font(.footnote)
      .sheet(isPresented: $shown) { FullOutputView(thread: thread, item: item) }
  }
}

/// The whole summary and output of a tool step, one piece at a time, so that the phone never holds more than one.
private struct FullOutputView: View {
  let thread: String
  let item: Item

  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  /// Where each piece up to the one shown starts.
  @State private var starts = [0]
  @State private var piece: OutputPiece?
  @State private var problem: String?

  var body: some View {
    NavigationStack {
      ScrollView {
        VStack(alignment: .leading, spacing: 12) {
          if let problem {
            Label(problem, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange)
          }
          if let piece {
            CodeBlock(piece.text)
          } else if problem == nil {
            ProgressView().frame(maxWidth: .infinity)
          }
        }
        .padding()
      }
      .themedScreen()
      .navigationTitle(item.name ?? String(localized: "Output"))
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Close") { dismiss() }
        }
        ToolbarItemGroup(placement: .bottomBar) {
          Button("Previous part", systemImage: "chevron.left") { starts.removeLast() }
            .disabled(starts.count == 1)
          Spacer()
          Button("Next part", systemImage: "chevron.right") {
            if let next = piece?.next { starts.append(next) }
          }
          .disabled(piece?.next == nil)
        }
      }
      .task(id: starts) { await load() }
    }
  }

  private func load() async {
    piece = nil
    problem = nil
    let request = PagingRequest.output(thread: thread, position: item.position, mark: item.mark, offset: starts.last ?? 0)
    do {
      piece = try await session.read(.paged(request), as: OutputPiece.self)?.value
    } catch {
      // Leaving a part before it arrived is no failure.
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }
}
