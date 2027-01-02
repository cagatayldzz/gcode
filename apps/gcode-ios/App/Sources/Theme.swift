// The look of the app: colours, sizes and the few shapes every screen shares, as a messenger's.
//
// The palette, the bubble with its tail and the floating glass surfaces are adapted from Messengera
// (https://github.com/tayfunerbilen/messengera), under its licence:
//
// MIT License
//
// Copyright (c) 2026 Tayfun Erbilen
//
// Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation
// files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy,
// modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software
// is furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE
// WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
// COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE,
// ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

import SwiftUI
import UIKit

// The palette, each colour with its light and its dark shade.
extension Color {
  /// What can be tapped, and what is unread.
  static let brand = Color(light: 0x0866FF, dark: 0x6AAEFF)
  /// Behind the bubbles and the lists.
  static let canvas = Color(light: 0xF4F6FA, dark: 0x0C0E12)
  /// An incoming bubble and a card.
  static let card = Color(light: 0xFFFFFF, dark: 0x23262C)
  /// A message of the user.
  static let bubbleUser = Color(light: 0xDCEAFF, dark: 0x173F75)
  /// Behind code, also inside a bubble.
  static let code = Color(light: 0xEEF2F8, dark: 0x16181D)
  static let hairline = Color(light: 0xDEE3EB, dark: 0x333841)
  /// Small grey text. The system's own grey is too pale on these backgrounds.
  static let meta = Color(light: 0x58616E, dark: 0xB4BCC8)

  /// A colour that follows the light and the dark appearance.
  private init(light: UInt32, dark: UInt32) {
    self.init(uiColor: UIColor { UIColor(hex: $0.userInterfaceStyle == .dark ? dark : light) })
  }
}

// Reads the palette's digits.
extension UIColor {
  /// An opaque colour from its six hexadecimal digits.
  fileprivate convenience init(hex: UInt32) {
    self.init(
      red: CGFloat(hex >> 16 & 0xFF) / 255, green: CGFloat(hex >> 8 & 0xFF) / 255, blue: CGFloat(hex & 0xFF) / 255, alpha: 1)
  }
}

/// The corners and the sizes the screens share.
enum Look {
  static let bubbleRadius: CGFloat = 20
  static let cardRadius: CGFloat = 22
  /// The smallest thing a finger hits reliably.
  static let hit: CGFloat = 44
  /// How wide the transcript and the message box grow, so that lines stay readable.
  static let readable: CGFloat = 760
}

// The surfaces the screens share.
extension View {
  /// A surface that floats over the content: glass, or a card before iOS 26.
  func floating(in shape: some Shape) -> some View {
    modifier(Floating(shape: shape))
  }

  /// The canvas behind a screen, also behind its list or form.
  func themedScreen() -> some View {
    scrollContentBackground(.hidden).background(Color.canvas.ignoresSafeArea())
  }

  /// Colour and shape of a bubble, with a fine edge that sets it off from the canvas.
  func bubbleSurface(own: Bool, tail: Bool = true) -> some View {
    let outline = BubbleOutline(own: own, tail: tail)
    return background {
      outline.fill(own ? Color.bubbleUser : Color.card)
        .overlay { outline.stroke(.primary.opacity(0.07), lineWidth: 0.5) }
    }
    .contentShape(.contextMenuPreview, outline)
  }

  /// A card of its own on the canvas.
  func card(padding: CGFloat = 14) -> some View {
    self.padding(padding)
      .frame(maxWidth: .infinity, alignment: .leading)
      .background(Color.card, in: RoundedRectangle(cornerRadius: Look.cardRadius, style: .continuous))
      .overlay(RoundedRectangle(cornerRadius: Look.cardRadius, style: .continuous).strokeBorder(.primary.opacity(0.07), lineWidth: 0.5))
  }
}

/// Draws what `floating(in:)` promises, opaque where the user asked for less transparency.
private struct Floating<Outline: Shape>: ViewModifier {
  @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
  let shape: Outline

  func body(content: Content) -> some View {
    if reduceTransparency {
      content.background { solid }
    } else if #available(iOS 26, *) {
      // Clear glass alone leaves too little to read the text against.
      content.glassEffect(.regular.tint(Color.card.opacity(0.75)).interactive(), in: shape)
    } else {
      content.background { solid.shadow(color: .black.opacity(0.08), radius: 6, y: 1) }
    }
  }

  private var solid: some View {
    shape.fill(Color.card).overlay { shape.stroke(Color.hairline, lineWidth: 0.5) }
  }
}

/// Glass elements next to each other are drawn together, otherwise each one would mirror its neighbour.
struct FloatingGroup<Content: View>: View {
  @ViewBuilder let content: Content

  var body: some View {
    if #available(iOS 26, *) {
      GlassEffectContainer(spacing: 8) { content }
    } else {
      content
    }
  }
}

/// Round corners, and a small tail on the side of the sender. The tail lies outside the frame, so bubbles stay aligned.
struct BubbleOutline: Shape {
  let own: Bool
  var tail = true

  func path(in rect: CGRect) -> Path {
    let body = Path(roundedRect: rect, cornerRadius: min(Look.bubbleRadius, rect.height / 2), style: .continuous)
    guard tail else { return body }
    var hook = Path()
    hook.move(to: CGPoint(x: rect.maxX, y: rect.maxY - 18))
    hook.addQuadCurve(to: CGPoint(x: rect.maxX + 6, y: rect.maxY), control: CGPoint(x: rect.maxX, y: rect.maxY - 4))
    hook.addQuadCurve(to: CGPoint(x: rect.maxX - 13, y: rect.maxY - 3.5), control: CGPoint(x: rect.maxX - 5, y: rect.maxY + 0.5))
    hook.closeSubpath()
    // The tail is drawn for the trailing side and mirrored for the leading one.
    if !own { hook = hook.applying(CGAffineTransform(translationX: rect.minX + rect.maxX, y: 0).scaledBy(x: -1, y: 1)) }
    return body.union(hook)
  }
}

/// A project as a round picture: its first letter on the colour it always has, or a speech bubble without one.
struct ProjectAvatar: View {
  let name: String
  var size: CGFloat = 52

  private static let colors: [Color] = [.blue, .indigo, .purple, .orange, .green, .teal, .pink, .gray]

  /// The same project keeps its colour across launches, which the language's own hashing does not promise.
  private var color: Color {
    Self.colors[name.unicodeScalars.reduce(0) { ($0 &* 31 &+ Int($1.value)) & 0xFFFF } % Self.colors.count]
  }

  var body: some View {
    Circle()
      .fill(color.gradient)
      .frame(width: size, height: size)
      .overlay {
        Group {
          if let first = name.first {
            Text(verbatim: first.uppercased())
          } else {
            Image(systemName: "bubble.left.fill")
          }
        }
        .font(.system(size: size * 0.42, weight: .semibold, design: .rounded))
        .foregroundStyle(.white)
      }
      .accessibilityHidden(true)
  }
}
