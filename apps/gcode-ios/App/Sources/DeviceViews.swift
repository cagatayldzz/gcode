import RemoteCore
import SwiftUI

/// The simulators and emulators of the computer, beside the screen of the one that is picked.
struct DevicesView: View {
  @Environment(AppModel.self) private var model

  var body: some View {
    @Bindable var model = model
    Split(selection: $model.navigation.device, empty: String(localized: "Pick a device")) {
      RemoteContent(request: .devices, every: .seconds(3)) { (list: DeviceList) in
        List(selection: $model.navigation.device) {
          ForEach(list.devices) { device in
            VStack(alignment: .leading) {
              Text(device.name)
              Text("\(device.detail) · \(device.step ?? device.state.capitalized)").font(.caption).foregroundStyle(.secondary)
            }
            .tag(device.id)
          }
          // What the computer lacks, so that an empty or partial list says why.
          if !list.problems.isEmpty {
            Section("Missing on your computer") {
              ForEach(list.problems, id: \.self) { Text($0).font(.footnote) }
            }
          }
        }
        .overlay {
          if list.devices.isEmpty && list.problems.isEmpty {
            ContentUnavailableView("No devices", systemImage: "iphone.slash", description: Text("Create one on your computer."))
          }
        }
      }
      .themedScreen()
      .navigationTitle("Devices")
    } detail: { device in
      DeviceScreenView(device: device)
    }
  }
}

/// A file from the computer, kept for sharing.
private struct SharedFile: Identifiable {
  let url: URL
  var id: URL { url }
}

/// The screen of one device, which takes touches, and the controls of the device.
private struct DeviceScreenView: View {
  let device: String

  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  @State private var viewer: DeviceViewer?
  @State private var linking = false
  @State private var link = ""
  @State private var installing = false
  @State private var log: String?
  @State private var shared: SharedFile?
  @State private var working = false
  /// Reset by the system when a gesture ends in any way, also one that is taken away.
  @GestureState private var touching = false

  var body: some View {
    ZStack {
      if let viewer, let data = viewer.frame?.image, let picture = UIImage(data: data) {
        screen(picture, viewer: viewer)
      } else {
        standing
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .safeAreaInset(edge: .top) { notes }
    .safeAreaInset(edge: .bottom) { keys }
    .themedScreen()
    .navigationTitle(viewer?.info?.name ?? String(localized: "Device"))
    .navigationBarTitleDisplayMode(.inline)
    .toolbar {
      ToolbarItem(placement: .topBarTrailing) { menu }
    }
    // Reading stops, and the computer gives up the screen, when the view is left or the app is not in front.
    .task(id: phase == .active) {
      guard phase == .active else { return }
      let viewer =
        self.viewer
        ?? DeviceViewer(device: device) { [session] in await session.connection() }
      self.viewer = viewer
      await viewer.run()
    }
    .alert("Open link", isPresented: $linking) {
      TextField("myapp://path or https://…", text: $link).textInputAutocapitalization(.never).autocorrectionDisabled()
      Button("Open") { act(.link(link)) }
      Button("Cancel", role: .cancel) {}
    }
    .sheet(isPresented: $installing) { InstallSheet(device: device) }
    .sheet(isPresented: Binding(get: { log != nil }, set: { if !$0 { log = nil } })) { logSheet }
    .sheet(item: $shared) { file in
      VStack(spacing: 16) {
        if let picture = UIImage(contentsOfFile: file.url.path) {
          Image(uiImage: picture).resizable().scaledToFit()
        }
        ShareLink("Share", item: file.url).buttonStyle(.borderedProminent)
      }
      .padding()
    }
  }

  private func screen(_ picture: UIImage, viewer: DeviceViewer) -> some View {
    Image(uiImage: picture)
      .resizable()
      .scaledToFit()
      .overlay {
        GeometryReader { area in
          Color.clear
            .contentShape(Rectangle())
            .gesture(
              DragGesture(minimumDistance: 0)
                .updating($touching) { _, down, _ in down = true }
                .onChanged { value in
                  viewer.drag(to: TouchPlace(at: (value.location.x, value.location.y), width: area.size.width, height: area.size.height))
                }
                .onEnded { value in
                  viewer.touch(
                    .up, at: TouchPlace(at: (value.location.x, value.location.y), width: area.size.width, height: area.size.height))
                }
            )
        }
      }
      .onChange(of: touching) { if !touching { viewer.lift() } }
      .accessibilityLabel("Screen of the device")
      .padding(8)
  }

  /// What stands in for the screen while there is no picture.
  @ViewBuilder private var standing: some View {
    if let info = viewer?.info, info.state == "off" {
      ContentUnavailableView {
        Label(info.name, systemImage: "power")
      } actions: {
        Button("Start") { act(.start) }.buttonStyle(.borderedProminent)
      }
    } else {
      VStack(spacing: 8) {
        ProgressView()
        Text(viewer?.info?.step ?? String(localized: "Connecting…")).foregroundStyle(.secondary)
        if viewer?.info?.failed == true {
          Button("Try again") { act(.start) }
        }
      }
    }
  }

  private var notes: some View {
    VStack(spacing: 4) {
      if let problem = viewer?.problem {
        Label(problem, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
      }
      if let message = viewer?.info?.message {
        Text(message).foregroundStyle(viewer?.info?.failed == true ? .orange : .secondary)
      }
      if viewer?.info?.touch == false {
        Text("Touches need AXe on your computer.").foregroundStyle(.secondary)
      }
      if viewer?.info?.recording == true {
        Label("Recording", systemImage: "record.circle").foregroundStyle(.red)
      }
    }
    .font(.footnote)
    .padding(.horizontal)
  }

  private var keys: some View {
    HStack(spacing: 32) {
      if viewer?.info?.platform == "android" {
        Button("Back", systemImage: "chevron.left") { act(.back) }
      }
      Button("Home", systemImage: "circle") { act(.home) }
      if viewer?.info?.platform == "android" {
        Button("Recent apps", systemImage: "square") { act(.recents) }
      }
      Button("Rotate", systemImage: "rotate.left") { act(.rotate) }
    }
    .labelStyle(.iconOnly)
    .font(.title3)
    .padding(.vertical, 8)
    .disabled(viewer?.info?.attached != true)
  }

  private var menu: some View {
    Menu("Device tools", systemImage: "ellipsis.circle") {
      Button("Take screenshot", systemImage: "camera") { fetch(.screenshot) }
      if viewer?.info?.recording == true {
        Button("Stop recording", systemImage: "stop.circle") { act(.finish) }
      } else {
        Button("Record screen", systemImage: "record.circle") { act(.record) }
      }
      if viewer?.info?.video == true {
        Button("Get last recording", systemImage: "square.and.arrow.down") { fetch(.video) }
      }
      Button("Open link…", systemImage: "link") { linking = true }
      Button("Install app…", systemImage: "square.and.arrow.down.on.square") { installing = true }
      Button("Show log", systemImage: "doc.text") { showLog() }
      Divider()
      Button("Turn off", systemImage: "power", role: .destructive) { act(.stop) }
    }
    .disabled(working || viewer?.info == nil)
  }

  private var logSheet: some View {
    NavigationStack {
      ScrollView {
        Text(log ?? "").font(.caption.monospaced()).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading).padding()
      }
      .defaultScrollAnchor(.bottom)
      .themedScreen()
      .navigationTitle("Log")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("Done") { log = nil } }
        ToolbarItem(placement: .primaryAction) { Button("Refresh", systemImage: "arrow.clockwise") { showLog() } }
      }
    }
  }

  private func act(_ action: DeviceAction) {
    Task { await session.perform(.device(device, action)) }
  }

  private func showLog() {
    Task {
      do {
        log = try await session.read(.device(device, .logs), as: DeviceLog.self)?.value.text
      } catch {
        session.failure = error.localizedDescription
      }
    }
  }

  /// Asks for a screenshot or video and offers it for sharing.
  private func fetch(_ action: DeviceAction) {
    working = true
    Task {
      defer { working = false }
      do {
        guard let file = try await session.read(.device(device, action), as: DeviceFile.self)?.value else { return }
        // Only the last part of the name, so that it stays in the temporary folder.
        let url = URL.temporaryDirectory.appending(path: URL(filePath: file.name).lastPathComponent)
        try file.data.write(to: url)
        shared = SharedFile(url: url)
      } catch {
        session.failure = error.localizedDescription
      }
    }
  }
}

/// The apps a project has built for this kind of device, to install one of them.
private struct InstallSheet: View {
  let device: String

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @State private var project = ""

  var body: some View {
    NavigationStack {
      VStack {
        let projects = session.overview?.projects ?? []
        Picker("Project", selection: $project) {
          ForEach(projects) { Text($0.name).tag($0.path) }
        }
        if !project.isEmpty {
          RemoteContent(request: .device(device, .builds(project: project))) { (found: DeviceBuilds) in
            List(found.builds) { build in
              Button(build.path) {
                Task {
                  if await session.perform(.device(device, .install(project: project, build: build.path))) { dismiss() }
                }
              }
            }
            .overlay {
              if found.builds.isEmpty {
                ContentUnavailableView(
                  "No builds", systemImage: "shippingbox",
                  description: Text("Build the app on your computer: an .apk, or an .app for the iOS simulator."))
              }
            }
          }
          .id(project)
        }
        Spacer()
      }
      .themedScreen()
      .navigationTitle("Install app")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
      }
      .onAppear {
        if project.isEmpty { project = model.navigation.project ?? session.overview?.projects.first?.path ?? "" }
      }
    }
  }
}
