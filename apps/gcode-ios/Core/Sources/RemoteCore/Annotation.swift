import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

/// The longer side of a sent picture, which keeps text readable and the message small.
public let annotationSide = 1600

/// Draws the marks onto a screenshot and returns it as a JPEG no larger than `side` on its longer side. Each stroke is a line
/// through points given as parts of the width and height, counted from the top left, so they fit however large the picture was
/// shown. Nil when the system cannot draw it.
public func annotated(_ image: CGImage, strokes: [[CGPoint]], side: Int = annotationSide) -> Data? {
  let scale = min(1, Double(side) / Double(max(image.width, image.height, 1)))
  let width = max(1, Int((Double(image.width) * scale).rounded()))
  let height = max(1, Int((Double(image.height) * scale).rounded()))
  guard
    let context = CGContext(
      data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
      bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
  else { return nil }
  context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
  context.setStrokeColor(CGColor(red: 1, green: 0.18, blue: 0.33, alpha: 1))
  context.setLineWidth(max(2, Double(max(width, height)) / 250))
  context.setLineCap(.round)
  context.setLineJoin(.round)
  for stroke in strokes {
    // The context counts from the bottom.
    let points = stroke.map { CGPoint(x: $0.x * Double(width), y: (1 - $0.y) * Double(height)) }
    guard let first = points.first else { continue }
    context.move(to: first)
    // A single point is drawn as a dot.
    for point in points.count == 1 ? points : Array(points.dropFirst()) { context.addLine(to: point) }
    context.strokePath()
  }
  let data = NSMutableData()
  guard let drawn = context.makeImage(),
    let target = CGImageDestinationCreateWithData(data, UTType.jpeg.identifier as CFString, 1, nil)
  else { return nil }
  CGImageDestinationAddImage(target, drawn, [kCGImageDestinationLossyCompressionQuality: 0.8] as CFDictionary)
  return CGImageDestinationFinalize(target) ? data as Data : nil
}
