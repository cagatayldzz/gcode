// swift-tools-version: 6.0
// The part of the mobile app without an interface: pairing, the protocol and the connection. It also builds on macOS, so that its
// tests run without a simulator.
import PackageDescription

let package = Package(
  name: "RemoteCore",
  platforms: [.iOS(.v17), .macOS(.v14)],
  products: [.library(name: "RemoteCore", targets: ["RemoteCore"])],
  targets: [
    .target(name: "RemoteCore", resources: [.copy("Resources/diagnostics.js")]),
    .testTarget(name: "RemoteCoreTests", dependencies: ["RemoteCore"]),
  ]
)
