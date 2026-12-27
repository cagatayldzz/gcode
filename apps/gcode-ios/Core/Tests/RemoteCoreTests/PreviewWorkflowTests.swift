#if os(macOS)
import AppKit
import Foundation
import Testing
import WebKit

@testable import RemoteCore

/// The link of the scripted host of `scripts/ci/test-mobile.sh`, which shares a fixture page.
private let hostLink = ProcessInfo.processInfo.environment["PAIRING_LINK"]

/// Collects what the page posts.
private final class Posted: NSObject, WKScriptMessageHandler {
  var log = DiagnosticLog()

  func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
    log.add(message.body)
  }
}

/// A fixture page of the computer updates over its WebSocket in a web view here, and a marked screenshot of it reaches a
/// conversation. A port that is not shared stays out of reach.
@MainActor @Test(.enabled(if: hostLink != nil), .timeLimit(.minutes(1)))
func previewsASharedPageAndSendsItsScreenshot() async throws {
  let pairing = try #require(hostLink.flatMap(Pairing.init(link:)))
  let client = Client(pairing: pairing)
  guard case .value(let list, _) = try await client.call(.previews, as: PreviewList.self, known: nil) else {
    throw RemoteError.garbled
  }
  let server = try #require(list.previews.first)
  await #expect(throws: RemoteError.self) { try await client.openTunnel(port: 1) }

  let secret = UUID().uuidString
  let forwarder = PreviewForwarder(port: server.port, secret: secret, computer: client)
  let port = try await forwarder.start()
  let address = try #require(URL(string: "http://localhost:\(port)/"))

  // Without the cookie another program on the device gets nothing.
  let plain = URLSession(configuration: .ephemeral)
  let (_, refusal) = try await plain.data(from: address)
  #expect((refusal as? HTTPURLResponse)?.statusCode == 403)

  let posted = Posted()
  let configuration = WKWebViewConfiguration()
  configuration.websiteDataStore = .nonPersistent()
  configuration.userContentController.addUserScript(
    WKUserScript(source: diagnosticsScript, injectionTime: .atDocumentStart, forMainFrameOnly: false))
  configuration.userContentController.add(posted, name: "diagnostics")
  let webView = WKWebView(frame: CGRect(x: 0, y: 0, width: 390, height: 600), configuration: configuration)
  let cookie = try #require(
    HTTPCookie(properties: [.name: PreviewForwarder.cookie, .value: secret, .domain: "localhost", .path: "/"]))
  await configuration.websiteDataStore.httpCookieStore.setCookie(cookie)
  webView.load(URLRequest(url: address))

  while webView.title != "Updated over WebSocket" { try await Task.sleep(for: .milliseconds(100)) }
  while !posted.log.entries.contains(where: { $0.text.contains("WebSocket") && $0.kind == .network }) {
    try await Task.sleep(for: .milliseconds(100))
  }
  #expect(posted.log.entries.contains { $0.text.contains("token=[redacted]") })
  #expect(!posted.log.entries.contains { $0.text.contains("fixture-secret") })

  let shot = try await webView.takeSnapshot(configuration: nil)
  var bounds = CGRect(origin: .zero, size: shot.size)
  let image = try #require(shot.cgImage(forProposedRect: &bounds, context: nil, hints: nil))
  let picture = try #require(annotated(image, strokes: [[CGPoint(x: 0.1, y: 0.1), CGPoint(x: 0.9, y: 0.2)]]))

  guard case .value(let started, _) = try await client.call(.start(project: "/sample", text: "Preview"), as: Started.self, known: nil)
  else { throw RemoteError.garbled }
  _ = try await client.call(.attach(thread: started.thread, text: "Look here", image: picture), as: Nothing.self, known: nil)
  guard
    case .value(let detail, _) = try await client.call(.thread(started.thread), as: ThreadDetail.self, known: nil)
  else { throw RemoteError.garbled }
  #expect(String(describing: detail.items).contains("Screenshot received: Look here"))

  await forwarder.stop()
  await client.close()
}
#endif
