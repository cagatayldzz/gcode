import PhotosUI
import RemoteCore
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// The button that adds files to a message: from the camera, the photo library, the Files app or the folder of the conversation or
/// project on the computer.
struct AttachButton: View {
  let place: Place

  @Environment(Session.self) private var session
  @State private var takingPhoto = false
  @State private var pickingPhotos = false
  @State private var pickingFiles = false
  @State private var browsing = false
  @State private var picked: [PhotosPickerItem] = []

  private var tray: AttachmentTray { session.tray(for: place) }

  var body: some View {
    Menu {
      if UIImagePickerController.isSourceTypeAvailable(.camera) {
        Button("Take photo", systemImage: "camera") { takingPhoto = true }
      }
      Button("Photo library", systemImage: "photo.on.rectangle") { pickingPhotos = true }
      Button("Choose file", systemImage: "doc") { pickingFiles = true }
      if session.supports(.folder) {
        Button("File on the computer", systemImage: "desktopcomputer") { browsing = true }
      }
    } label: {
      Label("Attach", systemImage: "plus")
    }
    .labelStyle(.iconOnly)
    .photosPicker(isPresented: $pickingPhotos, selection: $picked, maxSelectionCount: AttachmentRules.count, matching: .images)
    .onChange(of: picked) {
      let chosen = picked
      guard !chosen.isEmpty else { return }
      picked = []
      Task { await add(chosen) }
    }
    .fileImporter(isPresented: $pickingFiles, allowedContentTypes: [.image, .pdf, .text, .data], allowsMultipleSelection: true) { result in
      switch result {
      case .success(let files): Task { for file in files { await add(file) } }
      case .failure(let error): session.failure = error.localizedDescription
      }
    }
    .fullScreenCover(isPresented: $takingPhoto) {
      CameraPicker { photo in
        takingPhoto = false
        if let data = photo?.jpegData(compressionQuality: 0.9) { add(name: "photo.jpg", data: data) }
      }
      .ignoresSafeArea()
    }
    .sheet(isPresented: $browsing) {
      ProjectFilePicker(place: place) { path in
        if let problem = tray.add(file: path) { session.failure = problem }
      }
    }
  }

  private func add(name: String, data: Data) {
    if let problem = tray.add(name: name, data: data, session: session) { session.failure = "\(name): \(problem)" }
  }

  private func add(_ photos: [PhotosPickerItem]) async {
    for (number, photo) in photos.enumerated() {
      guard let data = try? await photo.loadTransferable(type: Data.self) else {
        session.failure = String(localized: "A photo could not be read.")
        continue
      }
      let type = photo.supportedContentTypes.first?.preferredFilenameExtension ?? "jpg"
      await addPicture(name: "photo-\(number + 1).\(type)", data: data)
    }
  }

  /// Reads a file of the Files app, off the main thread since it may have to be fetched first.
  private func add(_ file: URL) async {
    let name = file.lastPathComponent
    let read = await Task.detached { () -> Result<Data, Error> in
      let scoped = file.startAccessingSecurityScopedResource()
      defer { if scoped { file.stopAccessingSecurityScopedResource() } }
      return Result {
        // A large file is turned down before it is read into memory.
        let size = try file.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
        guard size <= AttachmentRules.size else { throw CocoaError(.fileReadTooLarge) }
        return try Data(contentsOf: file)
      }
    }.value
    switch read {
    case .success(let data):
      if UTType(filenameExtension: file.pathExtension)?.conforms(to: .image) == true {
        await addPicture(name: name, data: data)
      } else {
        add(name: name, data: data)
      }
    case .failure(let error): session.failure = "\(name): \(error.localizedDescription)"
    }
  }

  /// A picture the computer does not take, such as HEIC, is sent as a JPEG. SVG is text and goes as it is.
  private func addPicture(name: String, data: Data) async {
    if AttachmentRules.isPicture(data) || AttachmentRules.problem(with: data) == nil {
      add(name: name, data: data)
      return
    }
    let converted = await Task.detached { UIImage(data: data)?.jpegData(compressionQuality: 0.9) }.value
    add(name: (name as NSString).deletingPathExtension + ".jpg", data: converted ?? data)
  }
}

/// The files of the message being written, each with how far it got and a way to take it out.
struct AttachmentList: View {
  let place: Place

  @Environment(Session.self) private var session

  private var tray: AttachmentTray { session.tray(for: place) }

  var body: some View {
    if !tray.isEmpty {
      VStack(alignment: .leading, spacing: 6) {
        ForEach(tray.items) { item in
          row(item)
        }
      }
    }
  }

  private func row(_ item: Attachment) -> some View {
    HStack(spacing: 8) {
      AttachmentPreview(source: item.source)
      VStack(alignment: .leading, spacing: 2) {
        Text(item.name).lineLimit(1).truncationMode(.middle)
        switch item.state {
        case .waiting, .uploading: ProgressView(value: item.progress).accessibilityLabel("Uploading \(item.name)")
        case .ready:
          if case .file(let path) = item.source { Text(path).font(.footnote).foregroundStyle(.secondary).lineLimit(1) }
        case .failed(let reason): Text(reason).font(.footnote).foregroundStyle(.orange)
        }
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      if case .failed = item.state {
        Button("Try \(item.name) again", systemImage: "arrow.clockwise") { tray.retry(item.id, session: session) }
          .labelStyle(.iconOnly)
      }
      Button("Remove \(item.name)", systemImage: "xmark.circle.fill") { tray.remove(item.id, session: session) }
        .labelStyle(.iconOnly)
        .foregroundStyle(.secondary)
    }
    .font(.subheadline)
  }
}

/// A small picture of an attached picture, or a sign for what it is.
private struct AttachmentPreview: View {
  let source: Attachment.Source

  @State private var picture: UIImage?

  var body: some View {
    Group {
      if let picture {
        Image(uiImage: picture).resizable().scaledToFill()
      } else {
        Image(systemName: symbol).foregroundStyle(.secondary)
      }
    }
    .frame(width: 36, height: 36)
    .clipShape(RoundedRectangle(cornerRadius: 6))
    .accessibilityHidden(true)
    // Scaled down once, so that drawing the list does not decode the whole picture again.
    .task {
      guard case .data(let data) = source, AttachmentRules.isPicture(data) else { return }
      picture = await UIImage(data: data)?.byPreparingThumbnail(ofSize: CGSize(width: 108, height: 108))
    }
  }

  private var symbol: String {
    if case .file = source { "desktopcomputer" } else { "doc" }
  }
}

/// Browses the folder of a conversation or project on the computer and picks one file of it.
private struct ProjectFilePicker: View {
  let place: Place
  let pick: (String) -> Void

  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
      ProjectFolder(place: place, path: "") { path in
        pick(path)
        dismiss()
      }
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
        }
      }
    }
  }
}

/// One folder in that browser.
private struct ProjectFolder: View {
  let place: Place
  let path: String
  let pick: (String) -> Void

  @Environment(Session.self) private var session
  @State private var listing: FolderListing?
  @State private var problem: String?

  var body: some View {
    List {
      if let problem { Label(problem, systemImage: "exclamationmark.triangle") }
      ForEach(listing?.entries ?? [], id: \.name) { entry in
        let inside = path.isEmpty ? entry.name : "\(path)/\(entry.name)"
        if entry.folder {
          NavigationLink {
            ProjectFolder(place: place, path: inside, pick: pick)
          } label: {
            Label(entry.name, systemImage: "folder")
          }
        } else {
          Button { pick(inside) } label: { Label(entry.name, systemImage: "doc") }
        }
      }
      if listing?.truncated == true {
        Text("The folder holds more than is listed.").font(.subheadline).foregroundStyle(.secondary)
      }
    }
    .overlay { if listing == nil && problem == nil { ProgressView() } }
    .themedScreen()
    .navigationTitle(path.isEmpty ? String(localized: "Files") : path)
    .navigationBarTitleDisplayMode(.inline)
    .task {
      do {
        if let read = try await session.read(.folder(place, path: path), as: FolderListing.self) { listing = read.value }
      } catch {
        if !Task.isCancelled { problem = error.localizedDescription }
      }
    }
  }
}

/// The system's camera; it reports the photo, or nil when it was left without one.
private struct CameraPicker: UIViewControllerRepresentable {
  let taken: (UIImage?) -> Void

  func makeUIViewController(context: Context) -> UIImagePickerController {
    let camera = UIImagePickerController()
    camera.sourceType = .camera
    camera.delegate = context.coordinator
    return camera
  }

  func updateUIViewController(_ camera: UIImagePickerController, context: Context) {}

  func makeCoordinator() -> Coordinator { Coordinator(taken: taken) }

  final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
    let taken: (UIImage?) -> Void

    init(taken: @escaping (UIImage?) -> Void) {
      self.taken = taken
    }

    func imagePickerController(_ picker: UIImagePickerController, didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) {
      taken(info[.originalImage] as? UIImage)
    }

    func imagePickerControllerDidCancel(_ picker: UIImagePickerController) {
      taken(nil)
    }
  }
}
