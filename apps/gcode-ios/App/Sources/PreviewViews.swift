import RemoteCore
import SwiftUI
import WebKit

/// The development servers the computer shares, beside the page of the one that is open.
struct PreviewView: View {
  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  /// Nil until the computer has answered.
  @State private var servers: [PreviewServer]?
  @State private var problem: String?

  var body: some View {
    @Bindable var model = model
    Split(selection: $model.navigation.preview, empty: String(localized: "Pick a shared server")) {
      list
    } detail: { port in
      // Taken as shared until the computer says otherwise, so that the page does not wait for the list.
      PreviewScreen(port: port, shared: servers.map { $0.contains { $0.port == port } } ?? true)
    }
    // Looked at while on screen, which is how a share that was ended is noticed.
    .task(id: phase) {
      while phase == .active && !Task.isCancelled {
        await look()
        try? await Task.sleep(for: .seconds(3))
      }
    }
  }

  private var list: some View {
    @Bindable var model = model
    return List(selection: $model.navigation.preview) {
      if let problem {
        Label(problem, systemImage: "wifi.exclamationmark").font(.footnote).foregroundStyle(.orange)
      }
      ForEach(servers ?? []) { server in
        NavigationLink(value: server.port) {
          VStack(alignment: .leading) {
            Text("localhost:\(String(server.port))")
            Text(server.name).font(.footnote).foregroundStyle(.secondary)
          }
        }
      }
    }
    .overlay {
      if servers?.isEmpty == true {
        ContentUnavailableView(
          "Nothing is shared", systemImage: "globe",
          description: Text("On your computer, switch a development server on under Settings → Mobile."))
      } else if servers == nil && problem == nil {
        ProgressView()
      }
    }
    .themedScreen()
    .navigationTitle("Preview")
  }

  private func look() async {
    do {
      if let answer = try await session.read(.previews, as: PreviewList.self) { servers = answer.value.previews }
      problem = nil
    } catch {
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }
}

/// How wide the page is laid out.
enum PreviewWidth: String, CaseIterable {
  case fit = "Fit the screen"
  case phone = "Phone (390)"
  case tablet = "Tablet (768)"
  case desktop = "Desktop (1280)"

  /// The words shown for the choice.
  var title: String {
    switch self {
    case .fit: String(localized: "Fit the screen")
    case .phone: String(localized: "Phone (390)")
    case .tablet: String(localized: "Tablet (768)")
    case .desktop: String(localized: "Desktop (1280)")
    }
  }

  var points: CGFloat? {
    switch self {
    case .fit: nil
    case .phone: 390
    case .tablet: 768
    case .desktop: 1280
    }
  }
}

/// One shared server in a web view, with its reports and the screenshot to mark up.
struct PreviewScreen: View {
  let port: Int
  let shared: Bool

  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  @State private var page = PreviewPage()
  @State private var width = PreviewWidth.fit
  @State private var diagnosing = false
  @State private var shot: Shot?

  /// A picture of the page that is being marked up.
  struct Shot: Identifiable {
    let id = UUID()
    let image: UIImage
  }

  var body: some View {
    GeometryReader { space in
      // A wider page than fits is laid out at its width and shown smaller.
      let laid = width.points ?? space.size.width
      let scale = min(1, space.size.width / max(laid, 1))
      PageView(webView: page.webView)
        .frame(width: laid, height: space.size.height / max(scale, 0.01))
        .scaleEffect(scale)
        .frame(width: space.size.width, height: space.size.height)
    }
    .overlay {
      if !shared {
        ContentUnavailableView(
          "No longer shared", systemImage: "lock", description: Text("Share the server again on your computer."))
          .background(.background)
      }
    }
    .safeAreaInset(edge: .top) {
      if let failure = page.failure {
        Label(failure, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange).padding(.horizontal)
      }
    }
    .themedScreen()
    .navigationTitle("localhost:\(String(port))")
    .navigationBarTitleDisplayMode(.inline)
    .toolbar { toolbar }
    // The listener exists only while the page is on screen, the app in front and the server shared.
    .task(id: [phase == .background, shared]) {
      if shared && phase != .background {
        await page.connect(to: port, through: session)
      } else {
        await page.disconnect(forget: !shared)
      }
    }
    .onDisappear { Task { await page.disconnect(forget: false) } }
    .sheet(isPresented: $diagnosing) { DiagnosticsView(page: page) }
    .sheet(item: $shot) { AnnotationView(image: $0.image, address: "localhost:\(port)") }
  }

  @ToolbarContentBuilder
  private var toolbar: some ToolbarContent {
    ToolbarItemGroup(placement: .primaryAction) {
      Button("Reload", systemImage: "arrow.clockwise") { page.reload() }
        .keyboardShortcut("r", modifiers: [.command, .shift])
        .disabled(!shared)
      Button("Mark up a screenshot", systemImage: "pencil.tip.crop.circle") {
        Task { shot = await page.snapshot().map { Shot(image: $0) } }
      }
      .disabled(!shared || !session.supports(.attach))
      Menu("More", systemImage: "ellipsis.circle") {
        Button("Back", systemImage: "chevron.backward") { page.webView.goBack() }.disabled(!page.canGoBack)
        Button("Forward", systemImage: "chevron.forward") { page.webView.goForward() }.disabled(!page.canGoForward)
        Picker("Page width", selection: $width) {
          ForEach(PreviewWidth.allCases, id: \.self) { Text($0.title).tag($0) }
        }
        Button("Console and network", systemImage: "list.bullet.rectangle") { diagnosing = true }
      }
    }
  }
}

/// The web view of one preview with the listener that serves it and what the page reported.
@MainActor @Observable
final class PreviewPage: NSObject, WKNavigationDelegate, WKUIDelegate {
  private(set) var log = DiagnosticLog()
  private(set) var failure: String?
  private(set) var canGoBack = false
  private(set) var canGoForward = false

  @ObservationIgnored let webView: WKWebView
  @ObservationIgnored private var forwarder: PreviewForwarder?
  @ObservationIgnored private var computer: (any RemoteCalling)?
  /// The port listened on here; pages of this origin only are shown.
  @ObservationIgnored private var local: UInt16?
  /// Where the page was, to come back to it after the app was away.
  @ObservationIgnored private var path = "/"
  /// Counts the connections asked for, so that one overtaken by another is dropped.
  @ObservationIgnored private var generation = 0

  override init() {
    let configuration = WKWebViewConfiguration()
    // Nothing a previewed page stores outlives it.
    configuration.websiteDataStore = .nonPersistent()
    configuration.userContentController.addUserScript(
      WKUserScript(source: diagnosticsScript, injectionTime: .atDocumentStart, forMainFrameOnly: false))
    webView = WKWebView(frame: .zero, configuration: configuration)
    super.init()
    configuration.userContentController.add(Reports { [weak self] in self?.log.add($0) }, name: "diagnostics")
    webView.navigationDelegate = self
    webView.uiDelegate = self
    webView.allowsBackForwardNavigationGestures = true
  }

  /// Listens for the web view and loads the page, or keeps the one that is loaded when the address is the same.
  func connect(to port: Int, through session: Session) async {
    await disconnect(forget: false)
    generation += 1
    let mine = generation
    let computer = await session.connection()
    let secret = UUID().uuidString
    let forwarder = PreviewForwarder(port: port, secret: secret, computer: computer)
    do {
      let listening = try await forwarder.start()
      let cookie = HTTPCookie(properties: [.name: PreviewForwarder.cookie, .value: secret, .domain: "localhost", .path: "/"])
      if let cookie { await webView.configuration.websiteDataStore.httpCookieStore.setCookie(cookie) }
      guard mine == generation else {
        await forwarder.stop()
        await computer.close()
        return
      }
      (self.forwarder, self.computer) = (forwarder, computer)
      let kept = local == listening && webView.url?.scheme == "http"
      local = listening
      failure = nil
      if !kept, let url = URL(string: "http://localhost:\(listening)\(path)") { webView.load(URLRequest(url: url)) }
    } catch {
      await computer.close()
      failure = error.localizedDescription
    }
  }

  /// Ends the access of this page. `forget` also takes what is shown away, for a server that is no longer shared.
  func disconnect(forget: Bool) async {
    generation += 1
    let (forwarder, computer) = (self.forwarder, self.computer)
    (self.forwarder, self.computer) = (nil, nil)
    if forget {
      local = nil
      path = "/"
      webView.load(URLRequest(url: URL(string: "about:blank")!))
    }
    await forwarder?.stop()
    await computer?.close()
  }

  func reload() {
    if webView.url?.scheme == "http" {
      webView.reload()
    } else if let local, let url = URL(string: "http://localhost:\(local)\(path)") {
      webView.load(URLRequest(url: url))
    }
  }

  /// A picture of what the page shows.
  func snapshot() async -> UIImage? {
    try? await webView.takeSnapshot(configuration: nil)
  }

  func clearLog() {
    log.clear()
  }

  /// Whether the address belongs to the previewed server.
  private func isPage(_ url: URL) -> Bool {
    url.scheme == "about" || (url.scheme == "http" && ["localhost", "127.0.0.1"].contains(url.host()) && url.port == local.map(Int.init))
  }

  func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
    guard let url = action.request.url else { return .cancel }
    // Frames may embed what they like; the page itself stays on the shared server, and links elsewhere open in the browser.
    if action.targetFrame?.isMainFrame == false || isPage(url) { return .allow }
    if action.navigationType == .linkActivated { await UIApplication.shared.open(url) }
    return .cancel
  }

  func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    moved()
    failure = nil
  }

  func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
    failed(error)
  }

  func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
    failed(error)
  }

  /// A link meant for a new window opens here, under the same rule.
  func webView(
    _ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction,
    windowFeatures: WKWindowFeatures
  ) -> WKWebView? {
    webView.load(action.request)
    return nil
  }

  private func moved() {
    (canGoBack, canGoForward) = (webView.canGoBack, webView.canGoForward)
    if let url = webView.url, url.scheme == "http", isPage(url) {
      path = url.path() + (url.query().map { "?\($0)" } ?? "")
      if path.isEmpty { path = "/" }
    }
  }

  private func failed(_ error: Error) {
    moved()
    // A navigation that another one replaced is not a failure.
    guard (error as NSError).code != NSURLErrorCancelled else { return }
    failure = error.localizedDescription
  }
}

/// Passes on what the page posts. The web view keeps its handlers for as long as it lives, so this holds the page weakly.
private final class Reports: NSObject, WKScriptMessageHandler {
  private let take: @MainActor (Any) -> Void

  init(take: @escaping @MainActor (Any) -> Void) {
    self.take = take
  }

  func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
    take(message.body)
  }
}

/// The page's own web view in SwiftUI.
private struct PageView: UIViewRepresentable {
  let webView: WKWebView

  func makeUIView(context: Context) -> WKWebView { webView }

  func updateUIView(_ view: WKWebView, context: Context) {}
}

/// What the page wrote to its console and which requests it made, with secrets hidden.
private struct DiagnosticsView: View {
  let page: PreviewPage

  @Environment(\.dismiss) private var dismiss
  @State private var kind = Diagnostic.Kind.console

  var body: some View {
    let entries = page.log.entries.filter { $0.kind == kind }
    NavigationStack {
      List(entries) { entry in
        Text(entry.text)
          .font(.caption.monospaced())
          .foregroundStyle(entry.isError ? .red : .primary)
          .textSelection(.enabled)
      }
      .overlay {
        if entries.isEmpty { ContentUnavailableView("Nothing reported", systemImage: "list.bullet.rectangle") }
      }
      .safeAreaInset(edge: .top) {
        Picker("Reports", selection: $kind) {
          Text("Console").tag(Diagnostic.Kind.console)
          Text("Network").tag(Diagnostic.Kind.network)
        }
        .pickerStyle(.segmented)
        .padding(.horizontal)
      }
      .themedScreen()
      .navigationTitle("Diagnostics")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("Clear") { page.clearLog() } }
        ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
      }
    }
  }
}

/// Draws on a screenshot and sends it to a conversation.
struct AnnotationView: View {
  let image: UIImage
  let address: String

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  /// Lines as parts of the picture's width and height.
  @State private var strokes: [[CGPoint]] = []
  @State private var drawing = false
  @State private var note = ""
  @State private var thread: String?
  @State private var sending = false

  var body: some View {
    NavigationStack {
      VStack(spacing: 12) {
        Image(uiImage: image)
          .resizable()
          .scaledToFit()
          .overlay { marks }
          .frame(maxWidth: .infinity, maxHeight: .infinity)
        Picker("Conversation", selection: $thread) {
          Text("Pick a conversation").tag(String?.none)
          ForEach(session.overview?.threads ?? []) { Text($0.title).tag(String?.some($0.id)) }
        }
        TextField("What should be looked at?", text: $note, axis: .vertical)
          .lineLimit(1...4)
          .textFieldStyle(.roundedBorder)
      }
      .padding()
      .themedScreen()
      .navigationTitle("Screenshot")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
        ToolbarItem(placement: .primaryAction) {
          Button("Undo", systemImage: "arrow.uturn.backward") { _ = strokes.popLast() }.disabled(strokes.isEmpty)
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("Send") { send() }.disabled(thread == nil || sending)
        }
      }
      // The conversation that is open is the one meant.
      .onAppear {
        let listed = session.overview?.threads ?? []
        thread = listed.first { $0.id == model.navigation.thread }?.id
      }
      .failureAlert()
    }
    // Drawing downwards must not pull the sheet away.
    .interactiveDismissDisabled()
  }

  private var marks: some View {
    GeometryReader { space in
      Canvas { context, size in
        for stroke in strokes {
          let points = stroke.map { CGPoint(x: $0.x * size.width, y: $0.y * size.height) }
          guard let first = points.first else { continue }
          var line = Path()
          line.move(to: first)
          for point in points { line.addLine(to: point) }
          context.stroke(line, with: .color(.pink), style: StrokeStyle(lineWidth: 3, lineCap: .round, lineJoin: .round))
        }
      }
      .contentShape(Rectangle())
      .gesture(
        DragGesture(minimumDistance: 0)
          .onChanged { drag in
            let point = CGPoint(
              x: min(max(drag.location.x / space.size.width, 0), 1), y: min(max(drag.location.y / space.size.height, 0), 1))
            if drawing, !strokes.isEmpty {
              strokes[strokes.count - 1].append(point)
            } else {
              strokes.append([point])
              drawing = true
            }
          }
          .onEnded { _ in drawing = false })
      .accessibilityLabel("Drawing area")
    }
  }

  private func send() {
    guard let thread, let picture = image.cgImage.flatMap({ annotated($0, strokes: strokes) }) else {
      session.failure = String(localized: "The picture could not be made.")
      return
    }
    sending = true
    Task {
      let text = note.trimmingCharacters(in: .whitespacesAndNewlines)
      let words = text.isEmpty ? String(localized: "Screenshot of \(address)") : String(localized: "\(text)\n\n(Screenshot of \(address))")
      if await session.perform(.attach(thread: thread, text: words, image: picture)) { dismiss() }
      sending = false
    }
  }
}
