// Prints the first QR code in the pictures whose text starts with the prefix. Exits with 1 when none of them shows one.
//   qr <prefix> <picture>...
import CoreImage
import Foundation

let arguments = CommandLine.arguments.dropFirst()
guard let prefix = arguments.first else { exit(2) }
// High accuracy, because the code is a small part of a picture of a whole screen.
let detector = CIDetector(ofType: CIDetectorTypeQRCode, context: nil, options: [CIDetectorAccuracy: CIDetectorAccuracyHigh])

for path in arguments.dropFirst() {
  guard let picture = CIImage(contentsOf: URL(fileURLWithPath: path)) else { continue }
  for case let code as CIQRCodeFeature in detector?.features(in: picture) ?? [] {
    // Other codes may be on screen as well, such as one on a web page.
    guard let text = code.messageString, text.hasPrefix(prefix) else { continue }
    print(text)
    exit(0)
  }
}
exit(1)
