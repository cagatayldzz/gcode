// The full screen that reads the pairing code: the camera, a dimmed surround with a window to aim through, and the few
// controls over it.

import AVFoundation
import SwiftUI
import UIKit
import VisionKit

/// Asks for the camera, shows what it sees and stays until a code is accepted or the user leaves.
struct ScannerScreen: View {
  /// Whether the text of a code is accepted. A refused one leaves the camera running.
  let accepts: (String) -> Bool
  /// Called once with the accepted text, after the user saw that it was read.
  let found: (String) -> Void

  /// Where the camera stands: not yet answered, usable, forbidden by the user, or not usable for another reason.
  private enum Camera {
    case asking, ready, denied, unavailable
  }

  @Environment(\.dismiss) private var dismiss
  @Environment(\.openURL) private var openURL
  @Environment(\.scenePhase) private var phase
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var camera = Camera.asking
  @State private var accepted: String?
  /// Counts the refused codes, so that each one shows its warning for the full time.
  @State private var refusals = 0
  @State private var refused = false
  @State private var lit = false

  var body: some View {
    ZStack {
      Color.black.ignoresSafeArea()
      if camera == .ready {
        CameraFeed(read: read).ignoresSafeArea().accessibilityHidden(true)
      }
      switch camera {
      case .asking, .ready: aiming
      case .denied:
        notice(
          "Camera access is off", "Allow the camera in Settings, or paste the pairing link instead.", settings: true)
      case .unavailable:
        notice("The camera is not available", "Paste the pairing link instead.", settings: false)
      }
    }
    .overlay(alignment: .top) { bar }
    .environment(\.colorScheme, .dark)
    // Asked again on return, because the permission may have been given in Settings meanwhile.
    .task(id: phase) {
      // Leaving the app turns the light off, so the button must not keep showing it as on.
      guard phase == .active else {
        lit = false
        return
      }
      await prepare()
    }
    // The warning goes away by itself; a further refused code restarts the wait.
    .task(id: refusals) {
      guard refused else { return }
      try? await Task.sleep(for: .seconds(2.5))
      if !Task.isCancelled { refused = false }
    }
    // The green window stays for a moment before the screen closes, so the success is seen.
    .task(id: accepted) {
      guard let accepted else { return }
      try? await Task.sleep(for: .milliseconds(450))
      if !Task.isCancelled { found(accepted) }
    }
    .onDisappear { light(false) }
    .sensoryFeedback(.success, trigger: accepted) { _, new in new != nil }
    .sensoryFeedback(.warning, trigger: refusals)
  }

  /// The title, the window the code is held into and the state below it.
  private var aiming: some View {
    VStack(spacing: 24) {
      VStack(spacing: 8) {
        Text("Scan code").font(.title2.bold())
        Text("Point the camera at the code under Settings → Mobile on your computer.")
          .font(.subheadline)
          .foregroundStyle(.white.opacity(0.75))
      }
      .multilineTextAlignment(.center)
      .fixedSize(horizontal: false, vertical: true)
      Spacer(minLength: 0)
      // Only marks the place; the shade and the corners are drawn behind, over the whole screen.
      Color.clear
        .aspectRatio(1, contentMode: .fit)
        .frame(maxWidth: 280, maxHeight: 280)
        .anchorPreference(key: WindowBounds.self, value: .bounds) { $0 }
      status
      Spacer(minLength: 0)
      if camera == .ready, AVCaptureDevice.default(for: .video)?.hasTorch == true {
        torch
      }
    }
    .foregroundStyle(.white)
    .padding(.horizontal, 32)
    .padding(.top, 64)
    .padding(.bottom, 24)
    .backgroundPreferenceValue(WindowBounds.self) { anchor in
      GeometryReader { proxy in
        if let anchor {
          Aim(window: proxy[anchor], found: accepted != nil, sweeps: camera == .ready && accepted == nil && !reduceMotion)
        }
      }
      .ignoresSafeArea()
      .allowsHitTesting(false)
      .accessibilityHidden(true)
    }
  }

  /// What happened to the last code, in a capsule that keeps its height so the window does not jump.
  private var status: some View {
    Group {
      if accepted != nil {
        Label("Code read", systemImage: "checkmark.circle.fill").foregroundStyle(.green)
      } else if refused {
        Label("That is not a pairing code.", systemImage: "exclamationmark.triangle.fill").foregroundStyle(.yellow)
      } else {
        Label("Looking for a code…", systemImage: "qrcode.viewfinder").foregroundStyle(.white.opacity(0.75))
      }
    }
    .font(.subheadline.weight(.medium))
    .padding(.horizontal, 16)
    .frame(minHeight: Look.hit)
    .background(.ultraThinMaterial, in: Capsule())
    .animation(.default, value: refused)
    .animation(.default, value: accepted)
  }

  /// The light of the phone, for a screen that is hard to read in a dark room.
  private var torch: some View {
    Button {
      light(!lit)
    } label: {
      Image(systemName: lit ? "flashlight.on.fill" : "flashlight.off.fill")
        .font(.title2)
        .foregroundStyle(lit ? .black : .white)
        .frame(width: 60, height: 60)
        .background(lit ? AnyShapeStyle(.white) : AnyShapeStyle(.ultraThinMaterial), in: Circle())
    }
    .accessibilityLabel("Flashlight")
    .accessibilityAddTraits(lit ? .isSelected : [])
  }

  /// The way out, in the corner in every state.
  private var bar: some View {
    HStack {
      Button {
        dismiss()
      } label: {
        Image(systemName: "xmark")
          .font(.body.weight(.semibold))
          .foregroundStyle(.white)
          .frame(width: Look.hit, height: Look.hit)
          .background(.ultraThinMaterial, in: Circle())
      }
      .accessibilityLabel("Close")
      Spacer()
    }
    .padding(.horizontal, 16)
    .padding(.top, 8)
  }

  /// Shown instead of the window when there is no picture to aim with.
  private func notice(_ title: LocalizedStringKey, _ text: LocalizedStringKey, settings: Bool) -> some View {
    ContentUnavailableView {
      Label(title, systemImage: "camera.fill")
    } description: {
      Text(text)
    } actions: {
      if settings {
        Button("Open Settings") {
          if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
        }
        .buttonStyle(.borderedProminent)
        .buttonBorderShape(.capsule)
      }
    }
  }

  /// Asks for the camera the first time, and reads the answer every time after.
  private func prepare() async {
    guard await AVCaptureDevice.requestAccess(for: .video) else {
      camera = .denied
      return
    }
    // With the permission given, what is left is a restriction of the device or a camera in use elsewhere.
    camera = DataScannerViewController.isAvailable ? .ready : .unavailable
  }

  /// Takes the first accepted code; anything read after it is ignored.
  private func read(_ text: String) {
    guard accepted == nil else { return }
    if accepts(text) {
      accepted = text
      refused = false
      AccessibilityNotification.Announcement(String(localized: "Code read")).post()
    } else {
      refused = true
      refusals += 1
      AccessibilityNotification.Announcement(String(localized: "That is not a pairing code.")).post()
    }
  }

  /// Switches the torch, leaving the button off where the camera refuses.
  private func light(_ on: Bool) {
    guard let device = AVCaptureDevice.default(for: .video), device.hasTorch, (try? device.lockForConfiguration()) != nil
    else { return }
    device.torchMode = on && device.isTorchAvailable ? .on : .off
    lit = device.torchMode == .on
    device.unlockForConfiguration()
  }
}

/// Hands the place of the window from the layout to what is drawn behind it.
private struct WindowBounds: PreferenceKey {
  static let defaultValue: Anchor<CGRect>? = nil

  /// There is one window, so the first place reported is kept.
  static func reduce(value: inout Anchor<CGRect>?, nextValue: () -> Anchor<CGRect>?) {
    value = value ?? nextValue()
  }
}

/// The shade around the window, its four corners and the line that sweeps through it while nothing is read yet.
private struct Aim: View {
  let window: CGRect
  let found: Bool
  let sweeps: Bool

  private static let radius: CGFloat = 28

  var body: some View {
    ZStack {
      // The window is cut out of the shade by filling with the even-odd rule.
      Path { path in
        path.addRect(CGRect(x: -2000, y: -2000, width: 6000, height: 6000))
        path.addRoundedRect(in: window, cornerSize: CGSize(width: Self.radius, height: Self.radius), style: .continuous)
      }
      .fill(.black.opacity(0.6), style: FillStyle(eoFill: true))
      Corners(radius: Self.radius)
        .stroke(found ? Color.green : .white, style: StrokeStyle(lineWidth: 5, lineCap: .round))
        .frame(width: window.width, height: window.height)
        .position(x: window.midX, y: window.midY)
      if sweeps {
        SweepLine()
          .frame(width: window.width - 32, height: window.height - 32)
          .position(x: window.midX, y: window.midY)
      }
      if found {
        Image(systemName: "checkmark.circle.fill")
          .font(.system(size: 64))
          .foregroundStyle(.white, .green)
          .position(x: window.midX, y: window.midY)
          .transition(.scale.combined(with: .opacity))
      }
    }
    .animation(.spring(duration: 0.3), value: found)
  }
}

/// A soft line that moves up and down, which tells that the camera is looking.
private struct SweepLine: View {
  @State private var low = false

  var body: some View {
    GeometryReader { proxy in
      Capsule()
        .fill(LinearGradient(colors: [.clear, .brand, .clear], startPoint: .leading, endPoint: .trailing))
        .frame(height: 3)
        .shadow(color: .brand, radius: 8)
        .offset(y: low ? proxy.size.height - 3 : 0)
        .onAppear {
          withAnimation(.easeInOut(duration: 1.8).repeatForever(autoreverses: true)) { low = true }
        }
    }
  }
}

/// The four rounded corners of a square, without the sides between them.
private struct Corners: Shape {
  let radius: CGFloat
  var length: CGFloat = 20

  func path(in rect: CGRect) -> Path {
    var path = Path()
    // Each corner is given by its point and the directions that lead from it into the square.
    for (x, y, dx, dy) in [
      (rect.minX, rect.minY, 1.0, 1.0), (rect.maxX, rect.minY, -1.0, 1.0),
      (rect.maxX, rect.maxY, -1.0, -1.0), (rect.minX, rect.maxY, 1.0, -1.0),
    ] {
      path.move(to: CGPoint(x: x, y: y + dy * (radius + length)))
      path.addLine(to: CGPoint(x: x, y: y + dy * radius))
      path.addQuadCurve(to: CGPoint(x: x + dx * radius, y: y), control: CGPoint(x: x, y: y))
      path.addLine(to: CGPoint(x: x + dx * (radius + length), y: y))
    }
    return path
  }
}

/// The camera itself, which reports every new code it reads.
private struct CameraFeed: UIViewControllerRepresentable {
  let read: (String) -> Void

  func makeUIViewController(context: Context) -> DataScannerViewController {
    // The system's own guidance and highlighting are off, since the screen draws its own.
    let scanner = DataScannerViewController(
      recognizedDataTypes: [.barcode(symbologies: [.qr])], isGuidanceEnabled: false, isHighlightingEnabled: false)
    scanner.delegate = context.coordinator
    return scanner
  }

  func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {
    context.coordinator.read = read
    // Starting an already running scanner is harmless; a failure leaves the black screen with its way out.
    if !scanner.isScanning { try? scanner.startScanning() }
  }

  /// Releases the camera as soon as the screen goes away.
  static func dismantleUIViewController(_ scanner: DataScannerViewController, coordinator: Coordinator) {
    scanner.stopScanning()
  }

  func makeCoordinator() -> Coordinator {
    Coordinator(read: read)
  }

  /// Passes what the scanner recognises on to the screen.
  @MainActor
  final class Coordinator: NSObject, DataScannerViewControllerDelegate {
    var read: (String) -> Void

    init(read: @escaping (String) -> Void) {
      self.read = read
    }

    func dataScanner(_ dataScanner: DataScannerViewController, didAdd addedItems: [RecognizedItem], allItems: [RecognizedItem]) {
      for case .barcode(let code) in addedItems {
        if let text = code.payloadStringValue { read(text) }
      }
    }
  }
}
