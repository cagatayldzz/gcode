import RemoteCore
import SwiftUI
import VisionKit

/// Pairs with a computer by scanning its code or pasting its link.
struct PairingView: View {
  @Environment(AppModel.self) private var model
  @State private var scanning = false
  @State private var link = ""
  @State private var refused = false

  var body: some View {
    NavigationStack {
      Form {
        // The welcome stands on the canvas, above the ways to pair.
        Section {
          VStack(spacing: 14) {
            Image(systemName: "bubble.left.and.bubble.right.fill")
              .font(.largeTitle)
              .foregroundStyle(.white)
              .frame(width: 96, height: 96)
              .background(Color.blue.gradient, in: Circle())
              .accessibilityHidden(true)
            Text("On your computer, open \(appName), go to Settings → Mobile and switch on mobile access. Then scan the code shown there.")
              .foregroundStyle(Color.meta)
              .multilineTextAlignment(.center)
            if DataScannerViewController.isSupported {
              Button {
                scanning = true
              } label: {
                Label("Scan code", systemImage: "qrcode.viewfinder").frame(maxWidth: .infinity)
              }
              .buttonStyle(.borderedProminent)
              .buttonBorderShape(.capsule)
              .controlSize(.large)
            }
          }
          .frame(maxWidth: .infinity)
          .padding(.vertical, 12)
          .listRowBackground(Color.clear)
        }
        Section("Or paste the link") {
          TextField("Pairing link", text: $link)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
          Button("Pair") { use(link) }
            .disabled(link.isEmpty)
        }
        if refused {
          Section { Text("That is not a pairing code.").foregroundStyle(.red) }
        }
      }
      .themedScreen()
      .navigationTitle("Pair a computer")
      .sheet(isPresented: $scanning) {
        ScannerView { found in
          scanning = false
          use(found)
        }
        .ignoresSafeArea()
      }
    }
  }

  /// The user scanned or typed it on purpose, so it needs no further consent.
  private func use(_ text: String) {
    guard let pairing = Pairing(link: text) else {
      refused = true
      return
    }
    model.pair(pairing)
  }
}

/// The camera, which reports the first code it reads.
struct ScannerView: UIViewControllerRepresentable {
  let found: (String) -> Void

  func makeUIViewController(context: Context) -> DataScannerViewController {
    let scanner = DataScannerViewController(recognizedDataTypes: [.barcode(symbologies: [.qr])], isHighlightingEnabled: true)
    scanner.delegate = context.coordinator
    return scanner
  }

  func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {
    // Without permission for the camera this fails, and the link can be pasted instead.
    try? scanner.startScanning()
  }

  func makeCoordinator() -> Coordinator {
    Coordinator(found: found)
  }

  @MainActor
  final class Coordinator: NSObject, DataScannerViewControllerDelegate {
    private let found: (String) -> Void
    private var done = false

    init(found: @escaping (String) -> Void) {
      self.found = found
    }

    func dataScanner(_ dataScanner: DataScannerViewController, didAdd addedItems: [RecognizedItem], allItems: [RecognizedItem]) {
      for case .barcode(let code) in addedItems where !done {
        guard let text = code.payloadStringValue else { continue }
        done = true
        dataScanner.stopScanning()
        found(text)
      }
    }
  }
}
