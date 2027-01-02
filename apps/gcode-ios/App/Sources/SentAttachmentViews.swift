import RemoteCore
import SwiftUI
import UIKit

/// What is attached to a sent message, above its words: the pictures as tiles and the other files by name.
struct SentAttachments: View {
  let files: [SentMessage.File]
  let thread: String
  /// Opens a picture larger.
  let open: (SentMessage.File) -> Void

  @Environment(Session.self) private var session

  var body: some View {
    // A computer that cannot send pictures leaves their names.
    let pictures = session.supports(.attachment) ? files.filter(\.isPicture) : []
    let others = files.filter { !pictures.contains($0) }
    VStack(alignment: .trailing, spacing: 6) {
      if !pictures.isEmpty {
        // A scrolling row keeps many pictures from squeezing each other.
        ViewThatFits(in: .horizontal) {
          tiles(pictures)
          ScrollView(.horizontal, showsIndicators: false) { tiles(pictures) }
        }
      }
      ForEach(others) { file in
        Label("#\(file.number) \(file.name)", systemImage: "doc")
          .font(.footnote)
          .lineLimit(1)
          .truncationMode(.middle)
          .foregroundStyle(.secondary)
      }
    }
  }

  private func tiles(_ pictures: [SentMessage.File]) -> some View {
    HStack(spacing: 6) {
      ForEach(pictures) { file in
        Button { open(file) } label: {
          SentThumbnail(file: file, thread: thread)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Picture \(file.number)")
      }
    }
  }
}

/// One attached picture in small, with its number.
private struct SentThumbnail: View {
  let file: SentMessage.File
  let thread: String

  @Environment(Session.self) private var session
  @State private var picture: UIImage?
  @State private var missing = false

  /// The thumbnails made before, so that scrolling a row back does not ask the computer again.
  @MainActor private static let made = NSCache<NSString, UIImage>()

  var body: some View {
    ZStack {
      Color(.tertiarySystemFill)
      if let picture {
        Image(uiImage: picture).resizable().scaledToFit()
      } else if missing {
        Image(systemName: "photo").foregroundStyle(.secondary)
      } else {
        ProgressView()
      }
    }
    .frame(width: 128, height: 96)
    .clipShape(RoundedRectangle(cornerRadius: 10))
    .overlay(alignment: .bottomLeading) {
      Text(verbatim: "#\(file.number)")
        .font(.caption.bold())
        .padding(.horizontal, 5)
        .padding(.vertical, 2)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 5))
        .padding(4)
    }
    .task(id: file.path) { await load() }
  }

  private func load() async {
    let key = "\(thread)\n\(file.path)" as NSString
    if let kept = Self.made.object(forKey: key) {
      picture = kept
      return
    }
    missing = false
    let read = try? await session.read(.attachment(thread: thread, path: file.path), as: SentMessage.Picture.self)
    let small = await read.flatMap { UIImage(data: $0.value.image) }?.byPreparingThumbnail(ofSize: CGSize(width: 512, height: 512))
    // Leaving the screen is not a failure; the task runs again when the tile comes back.
    if let small {
      Self.made.setObject(small, forKey: key)
      picture = small
    } else if !Task.isCancelled {
      missing = true
    }
  }
}

/// An attached picture by itself, to be pinched larger.
struct SentPictureSheet: View {
  let file: SentMessage.File
  let thread: String

  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @State private var data: Data?
  @State private var problem: String?

  var body: some View {
    NavigationStack {
      Group {
        if let data {
          PicturePreview(data: data)
        } else if let problem {
          ContentUnavailableView(problem, systemImage: "photo")
        } else {
          ProgressView()
        }
      }
      .themedScreen()
      .navigationTitle(Text(verbatim: "#\(file.number)"))
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Close") { dismiss() }
        }
      }
    }
    .task {
      do {
        if let read = try await session.read(.attachment(thread: thread, path: file.path), as: SentMessage.Picture.self) {
          data = read.value.image
        }
      } catch {
        if !Task.isCancelled { problem = error.localizedDescription }
      }
    }
  }
}
