import CoreGraphics
import Foundation
import ImageIO
import Testing

@testable import RemoteCore

@Test(arguments: [
  ("GET /api?token=abc123&page=2", "abc123"), ("Authorization: Bearer abc.def-123", "abc.def-123"),
  (#"{"password":"hunter2","user":"a"}"#, "hunter2"), ("https://me:hunter2@host/", "hunter2"),
  ("jwt eyJhbGciOi.eyJzdWIi.c2lnbmF0dXJl end", "eyJzdWIi"), ("using sk-abcdefghij1234", "abcdefghij1234"),
  ("/cb?code=4%2FabcDEF", "abcDEF"), ("apiKey = XYZ987", "XYZ987"),
])
func hidesSecrets(text: String, secret: String) {
  #expect(!redacted(text).contains(secret), "\(redacted(text))")
  #expect(redacted(text).contains("[redacted]"))
}

@Test func leavesOrdinaryTextAlone() {
  let text = "GET http://localhost:5173/src/main.ts?t=17 → 200 (12 ms); status code: 404"
  #expect(redacted(text) == text)
}

@Test func keepsTheLatestReports() {
  var log = DiagnosticLog()
  log.add("not a report")
  log.add(["kind": "console", "level": "log"])
  #expect(log.entries.isEmpty)
  for number in 0..<(DiagnosticLog.limit + 5) {
    log.add(["kind": "network", "level": number == DiagnosticLog.limit + 4 ? "error" : "info", "text": "request \(number)"])
  }
  #expect(log.entries.count == DiagnosticLog.limit)
  #expect(log.entries.first?.text == "request 5")
  #expect(log.entries.last?.isError == true)
}

@Test func carriesTheDiagnosticsScript() {
  #expect(diagnosticsScript.contains("messageHandlers.diagnostics"))
}

@Test func drawsMarksOnASmallerPicture() throws {
  let context = try #require(
    CGContext(
      data: nil, width: 1000, height: 3200, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
      bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
  let blank = try #require(context.makeImage())
  let data = try #require(annotated(blank, strokes: [[CGPoint(x: 0, y: 0.5), CGPoint(x: 1, y: 0.5)]]))
  let source = try #require(CGImageSourceCreateWithData(data as CFData, nil))
  let image = try #require(CGImageSourceCreateImageAtIndex(source, 0, nil))
  #expect(image.width == 500 && image.height == annotationSide)
  // The line crosses the middle of the black picture.
  let pixels = try #require(image.dataProvider?.data as Data?)
  let middle = image.bytesPerRow * (image.height / 2) + (image.bitsPerPixel / 8) * (image.width / 2)
  #expect(pixels[middle..<(middle + 3)].max() ?? 0 > 200)
}
