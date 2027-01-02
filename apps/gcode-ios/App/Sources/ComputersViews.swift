import RemoteCore
import SwiftUI

/// The saved computers: which one is in use, how each answered last and the way to pair another.
struct ComputersView: View {
  @Environment(AppModel.self) private var model
  @Environment(\.scenePhase) private var phase
  @State private var pairing = false

  var body: some View {
    List {
      Section {
        ForEach(model.catalog.hosts) { host in
          NavigationLink {
            ComputerView(computer: host.id)
          } label: {
            ComputerRow(host: host, current: host.id == model.catalog.selected)
          }
        }
      } footer: {
        Text("Only the computer in use is asked in the background. The others are asked while this list is on screen.")
      }
      Section {
        Button("Pair another computer", systemImage: "plus") { pairing = true }
      }
    }
    .themedScreen()
    .navigationTitle("Computers")
    .sheet(isPresented: $pairing) { PairingView() }
    .refreshable { await look(force: true) }
    // Ends with the screen and with the app leaving the front, so that nothing is scanned unseen.
    .task(id: phase) {
      while phase == .active && !Task.isCancelled {
        await look()
        try? await Task.sleep(for: .seconds(15))
      }
    }
  }

  /// The computer in use is known from its session; the others are greeted when they are due.
  private func look(force: Bool = false) async {
    let others = model.catalog.hosts.filter { $0.id != model.session?.pairing.pin }
    await model.probe.look(at: others, force: force) { model.observe($0, $1) }
  }
}

/// One computer in the list.
private struct ComputerRow: View {
  let host: SavedHost
  let current: Bool

  var body: some View {
    HStack {
      VStack(alignment: .leading, spacing: 2) {
        Text(host.title)
        HStack(spacing: 4) {
          Text(host.state.title).foregroundStyle(host.state.advice == nil ? Color.secondary : Color.orange)
          if let seen = host.lastSeen {
            Text("· seen \(seen.formatted(.relative(presentation: .named)))").foregroundStyle(.secondary)
          }
        }
        .font(.footnote)
      }
      Spacer()
      if current {
        Image(systemName: "checkmark").foregroundStyle(.tint).accessibilityLabel("In use")
      }
    }
  }
}

/// One saved computer: what identifies it, what it can do, switching to it and forgetting it.
private struct ComputerView: View {
  let computer: String

  @Environment(AppModel.self) private var model
  @Environment(\.dismiss) private var dismiss
  @State private var renaming = false
  @State private var name = ""
  @State private var removing = false

  var body: some View {
    Group {
      if let host = model.catalog[computer] {
        form(host)
      }
    }
    .themedScreen()
    .navigationTitle(model.catalog[computer]?.title ?? String(localized: "Computer"))
    .navigationBarTitleDisplayMode(.inline)
  }

  private func form(_ host: SavedHost) -> some View {
    Form {
      if computer != model.catalog.selected {
        Section {
          Button("Use this computer") { model.use(computer) }
        }
      }
      Section {
        LabeledContent("Status", value: host.state.title)
        if let seen = host.lastSeen {
          LabeledContent("Last seen", value: seen.formatted(date: .abbreviated, time: .shortened))
        }
      } footer: {
        if let advice = host.state.advice { Text(advice) }
      }
      Section("Identity and route") {
        LabeledContent("Certificate", value: String(host.id.prefix(16)))
        ForEach(host.pairing.hosts, id: \.self) { address in
          LabeledContent(address, value: routeWord(ConnectionRoute(address: address)))
        }
        LabeledContent("Port", value: String(host.pairing.port))
      }
      if let version = host.version {
        Section("Capabilities") {
          LabeledContent("Protocol version", value: String(version))
          LabeledContent("Offers", value: Destination.allCases.filter { host.offers($0) == true }.map(\.title).joined(separator: ", "))
        }
      }
      Section {
        NavigationLink("Connection diagnostics") { ConnectionDiagnosticsView(computer: computer) }
        Button("Rename") {
          name = host.name
          renaming = true
        }
        Button("Remove this computer", role: .destructive) { removing = true }
      }
    }
    .alert("Name this computer", isPresented: $renaming) {
      TextField(host.computer.isEmpty ? String(localized: "Name") : host.computer, text: $name)
      Button("Save") { model.rename(computer, to: name) }
      Button("Cancel", role: .cancel) {}
    }
    .confirmationDialog("Remove this computer?", isPresented: $removing, titleVisibility: .visible) {
      Button("Remove", role: .destructive) {
        dismiss()
        model.remove(computer)
      }
    } message: {
      Text("Its pairing and the drafts kept for it are deleted from this phone.")
    }
  }
}

/// What the connections to a computer did since the app started, and the report the user can share.
struct ConnectionDiagnosticsView: View {
  let computer: String

  @Environment(AppModel.self) private var model
  @State private var taken: ConnectionLog.Snapshot?
  /// Off each time the screen opens, so that addresses are only shared when chosen for this report.
  @State private var addresses = false

  var body: some View {
    Form {
      if let host = model.catalog[computer] {
        Section {
          LabeledContent("Status", value: host.state.title)
          LabeledContent("Network", value: network)
          ForEach(host.pairing.hosts, id: \.self) { LabeledContent("Address", value: $0) }
          LabeledContent("Port", value: String(host.pairing.port))
          LabeledContent("Last success", value: taken?.lastSuccess?.formatted(date: .omitted, time: .standard) ?? String(localized: "None yet"))
          LabeledContent("Greeting round trip", value: taken?.roundTrip.map { String(localized: "\($0) ms") } ?? String(localized: "Unknown"))
          LabeledContent("Sent", value: bytes(taken?.bytesSent))
          LabeledContent("Received", value: bytes(taken?.bytesReceived))
        } footer: {
          if let advice = host.state.advice { Text(advice) }
        }
        Section {
          Toggle("Include addresses", isOn: $addresses)
          ShareLink("Export report", item: report(host))
        } footer: {
          Text("The report holds no secret, computer name, file name or conversation. Addresses are in it only with the switch on.")
        }
        Section("Events") {
          if taken?.events.isEmpty != false {
            Text("Nothing since the app started").foregroundStyle(.secondary)
          }
          ForEach(taken?.events.reversed() ?? []) { event in
            VStack(alignment: .leading) {
              Text(event.text(includeAddress: addresses))
              Text(event.at.formatted(date: .omitted, time: .standard)).font(.footnote).foregroundStyle(.secondary)
            }
          }
        }
      }
    }
    .themedScreen()
    .navigationTitle("Diagnostics")
    .navigationBarTitleDisplayMode(.inline)
    // The log is not observed, so it is read again while the screen is up.
    .task {
      while !Task.isCancelled {
        taken = model.log(of: computer).snapshot
        try? await Task.sleep(for: .seconds(1))
      }
    }
  }

  private var network: String {
    guard let kind = model.network.kind else { return String(localized: "Unknown") }
    return networkWord(kind) + (model.network.vpn ? String(localized: " with VPN") : "")
  }

  private func bytes(_ count: Int?) -> String {
    Int64(count ?? 0).formatted(.byteCount(style: .file))
  }

  private func report(_ host: SavedHost) -> String {
    let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "unknown"
    return model.log(of: computer).report(for: host, includeAddresses: addresses, app: version)
  }
}

/// How an address is reached, in the phone's language.
private func routeWord(_ route: ConnectionRoute) -> String {
  switch route {
  case .privateNetwork: String(localized: "private network (Tailscale)")
  case .localName: String(localized: "local name")
  case .localNetwork: String(localized: "local network")
  case .other: String(localized: "other")
  }
}

/// The kind of network the phone is on.
private func networkWord(_ kind: NetworkKind) -> String {
  switch kind {
  case .none: String(localized: "no network")
  case .wifi: String(localized: "Wi-Fi")
  case .cellular: String(localized: "cellular")
  case .wired: String(localized: "wired")
  case .other: String(localized: "other")
  }
}
