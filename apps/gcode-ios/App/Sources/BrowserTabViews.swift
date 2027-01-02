import RemoteCore
import SwiftUI

/// The browser tabs the computer's user shares, beside the page of the one that is picked.
struct BrowserTabsView: View {
  @Environment(AppModel.self) private var model

  var body: some View {
    @Bindable var model = model
    Split(selection: $model.navigation.browserTab, empty: String(localized: "Pick a shared tab")) {
      RemoteContent(request: .browser(.tabs), every: .seconds(3)) { (found: SharedTabs) in
        List(selection: $model.navigation.browserTab) {
          ForEach(found.tabs) { tab in
            VStack(alignment: .leading) {
              Text(tab.title).lineLimit(1)
              Text(tab.url).font(.footnote).foregroundStyle(.secondary).lineLimit(1)
            }
            .tag(tab.id)
          }
        }
        .overlay {
          if found.tabs.isEmpty {
            ContentUnavailableView(
              "Nothing is shared", systemImage: "macwindow",
              description: Text("On your computer, switch a browser tab on under Settings → Mobile."))
          }
        }
      }
      .themedScreen()
      .navigationTitle("Browser")
    } detail: { tab in
      BrowserTabScreen(tab: tab)
    }
  }
}

/// The page of one shared tab, which takes taps, scrolls and text.
private struct BrowserTabScreen: View {
  let tab: String

  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  @State private var viewer: BrowserViewer?
  @State private var typing = false
  @State private var text = ""
  @State private var addressing = false
  @State private var address = ""
  @State private var closing = false
  @State private var shot: Shot?
  @FocusState private var focused: Bool

  /// A picture of the page that is being marked up.
  private struct Shot: Identifiable {
    let id = UUID()
    let image: UIImage
  }

  var body: some View {
    ZStack {
      if let viewer, let data = viewer.frame?.image, let picture = UIImage(data: data) {
        page(picture, viewer: viewer)
      } else {
        standing
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .safeAreaInset(edge: .top) {
      if let problem = viewer?.problem {
        Label(problem, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange).padding(.horizontal)
      }
    }
    .safeAreaInset(edge: .bottom) { if typing { keyboard } }
    .themedScreen()
    .navigationTitle("Browser tab")
    .navigationBarTitleDisplayMode(.inline)
    .toolbar { toolbar }
    // Pictures are asked for only while the page is on screen and the app in front.
    .task(id: phase == .active) {
      guard phase == .active else {
        (typing, text) = (false, "")
        return
      }
      let viewer = self.viewer ?? BrowserViewer(tab: tab) { [session] in await session.connection() }
      self.viewer = viewer
      await viewer.run()
    }
    .alert("Open address", isPresented: $addressing) {
      TextField("https://…", text: $address).textInputAutocapitalization(.never).autocorrectionDisabled()
      Button("Open") { act(.open(address)) }
      Button("Cancel", role: .cancel) {}
    }
    .confirmationDialog("Close this tab on your computer?", isPresented: $closing, titleVisibility: .visible) {
      Button("Close tab", role: .destructive) { act(.close) }
    }
    .sheet(item: $shot) { AnnotationView(image: $0.image, address: String(localized: "the computer's browser tab")) }
  }

  private func page(_ picture: UIImage, viewer: BrowserViewer) -> some View {
    Image(uiImage: picture)
      .resizable()
      .scaledToFit()
      .overlay {
        GeometryReader { area in
          Color.clear
            .contentShape(Rectangle())
            .gesture(
              SpatialTapGesture().onEnded { tap in
                viewer.send(.tap(place(tap.location, in: area.size)))
              }
            )
            .simultaneousGesture(
              DragGesture(minimumDistance: 12).onEnded { drag in
                // The page moves with the finger, so it scrolls the other way.
                let along = { (moved: CGFloat, length: CGFloat) in Int((-moved / max(length, 1) * 10_000).rounded()) }
                viewer.send(
                  .scroll(
                    place(drag.startLocation, in: area.size), dx: along(drag.translation.width, area.size.width),
                    dy: along(drag.translation.height, area.size.height)))
              })
        }
      }
      .opacity(viewer.live ? 1 : 0.6)
      .accessibilityLabel("Page of the computer's browser")
      .padding(8)
  }

  private func place(_ point: CGPoint, in size: CGSize) -> TouchPlace {
    TouchPlace(at: (point.x, point.y), width: size.width, height: size.height)
  }

  /// What stands in for the page while there is no picture.
  @ViewBuilder private var standing: some View {
    switch viewer?.block {
    case .revoked:
      ContentUnavailableView(
        "No longer shared", systemImage: "lock", description: Text("Share the tab again on your computer."))
    case .hidden:
      ContentUnavailableView {
        Label("Not on screen", systemImage: "eye.slash")
      } description: {
        Text("The tab has to be visible on your computer, with its window not minimized.")
      } actions: {
        Button("Show on computer") { act(.select) }.buttonStyle(.borderedProminent)
      }
    case .sensitive:
      ContentUnavailableView(
        "Finish this on your computer", systemImage: "hand.raised",
        description: Text("The page asks for a password, a code or a card, so it is not sent to the phone."))
    default:
      ProgressView()
    }
  }

  private var keyboard: some View {
    HStack {
      TextField("Text for the tapped field", text: $text)
        .textInputAutocapitalization(.never)
        .autocorrectionDisabled()
        .textFieldStyle(.roundedBorder)
        .focused($focused)
        .onSubmit { type() }
      Button("Type", systemImage: "arrow.up.circle.fill") { type() }.disabled(text.isEmpty)
      Button("Delete", systemImage: "delete.left") { viewer?.send(.key("backspace")) }
      Button("Return", systemImage: "return") { viewer?.send(.key("enter")) }
      Button("Escape", systemImage: "escape") { viewer?.send(.key("escape")) }
    }
    .labelStyle(.iconOnly)
    .disabled(viewer?.live != true)
    .padding(8)
    .background(.bar)
  }

  @ToolbarContentBuilder
  private var toolbar: some ToolbarContent {
    ToolbarItemGroup(placement: .primaryAction) {
      Button("Keyboard", systemImage: "keyboard") {
        typing.toggle()
        focused = typing
      }
      Button("Mark up a screenshot", systemImage: "pencil.tip.crop.circle") {
        shot = viewer?.frame?.image.flatMap(UIImage.init(data:)).map { Shot(image: $0) }
      }
      .disabled(viewer?.live != true || !session.supports(.attach))
      Menu("More", systemImage: "ellipsis.circle") {
        Button("Back", systemImage: "chevron.backward") { act(.back) }
        Button("Forward", systemImage: "chevron.forward") { act(.forward) }
        Button("Reload", systemImage: "arrow.clockwise") { act(.reload) }
        Button("Open address…", systemImage: "globe") {
          address = ""
          addressing = true
        }
        Button("Show on computer", systemImage: "desktopcomputer") { act(.select) }
        Divider()
        Button("Close tab", systemImage: "xmark", role: .destructive) { closing = true }
      }
    }
  }

  private func type() {
    guard !text.isEmpty else { return }
    viewer?.send(.text(text))
    text = ""
  }

  private func act(_ action: BrowserAction) {
    Task { await session.perform(.browser(.act(tab: tab, action))) }
  }
}
