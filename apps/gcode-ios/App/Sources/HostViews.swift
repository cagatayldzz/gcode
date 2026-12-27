import RemoteCore
import SwiftUI

/// Picks the profile the computer's figures and settings are shown for. It changes nothing on the computer.
private struct ProfilePicker: View {
  let host: HostSummary

  var body: some View {
    // One profile leaves nothing to choose.
    if host.profiles.count > 1 {
      Picker("Profile", selection: Binding(get: { host.shownProfile }, set: { host.choose(profile: $0) })) {
        ForEach(host.profiles) { profile in
          Text(profile.open ? profile.name : "\(profile.name) (no window open)").tag(Optional(profile.id))
            .selectionDisabled(!profile.open)
        }
      }
    }
  }
}

/// Why a read failed, above what was read before.
private struct ProblemNote: View {
  let problem: String?

  var body: some View {
    if let problem {
      Label(problem, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange)
    }
  }
}

/// What the accounts have used: their limits now, and the tokens and estimated cost of a period.
struct UsageScreen: View {
  let host: HostSummary

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session

  var body: some View {
    List {
      Section {
        ProfilePicker(host: host)
        Picker("Period", selection: Binding(get: { host.days }, set: { host.choose(days: $0) })) {
          ForEach(HostSummary.periods, id: \.self) { Text($0 == 1 ? "24h" : "\($0)d").tag($0) }
        }
        .pickerStyle(.segmented)
        ProblemNote(problem: host.problem)
      }
      if let usage = host.usage {
        total(usage)
        ForEach(usage.accounts) { account($0) }
      } else if host.problem == nil {
        ProgressView("Reading session logs…").frame(maxWidth: .infinity)
      }
    }
    .navigationTitle("Usage")
    .refreshable { await host.readUsage(from: session) }
    .task(id: Reading(profile: host.profile, days: host.days, reload: model.reload)) {
      // The list of profiles comes with the settings.
      await host.readSettings(from: session)
      repeat {
        await host.readUsage(from: session)
        // The assistants are asked for their limits when this screen is opened, and take a while.
        guard host.usage?.waiting == true else { return }
        try? await Task.sleep(for: .seconds(3))
      } while !Task.isCancelled
    }
  }

  private struct Reading: Equatable {
    let profile: String?
    let days: Int
    let reload: Int
  }

  private func total(_ usage: UsageSummary) -> some View {
    Section {
      if let total = usage.total {
        figures(total)
        ForEach(usage.assistants, id: \.name) { assistant in
          LabeledContent(assistant.name, value: "\(cost(assistant.totals)) · \(short(assistant.totals.tokens))")
        }
      } else {
        Text("No session logs are available.").foregroundStyle(.secondary)
      }
    } header: {
      Text("All accounts, \(date(usage.from).formatted(date: .abbreviated, time: .shortened)) to now")
    } footer: {
      Text(
        "Costs are estimates at list prices, read from the session logs of your computer. They are not a bill."
          + ((usage.total?.unpriced ?? 0) > 0 ? " \(short(usage.total?.unpriced ?? 0)) tokens of models without a price are left out." : ""))
    }
  }

  @ViewBuilder
  private func figures(_ totals: Totals) -> some View {
    LabeledContent("Estimated cost", value: cost(totals))
    LabeledContent("Tokens", value: short(totals.tokens))
    LabeledContent("Sessions", value: String(totals.sessions))
    LabeledContent("Cached input", value: short(totals.cached))
    LabeledContent("Output", value: short(totals.output))
    LabeledContent("Estimated cache savings", value: money(totals.saved))
  }

  private func account(_ account: AccountUsage) -> some View {
    Section {
      switch account.limits {
      case .known:
        ForEach(account.windows, id: \.window) { limit($0) }
      case .waiting:
        Text("Asking for the limits…").foregroundStyle(.secondary)
      case .silent:
        Text("The assistant gave no limits.").foregroundStyle(.secondary)
      }
      if let totals = account.totals {
        LabeledContent("Estimated cost", value: cost(totals))
        LabeledContent("Tokens", value: short(totals.tokens))
      } else {
        LabeledContent("Cost and tokens", value: "Not available")
      }
    } header: {
      Text("\(account.assistant) · \(account.account)\(account.chosen ? " · In use" : "")")
    }
  }

  private func limit(_ window: LimitWindow) -> some View {
    VStack(alignment: .leading, spacing: 4) {
      LabeledContent(window.title, value: "\(window.percent)% used")
      ProgressView(value: min(max(window.used, 0), 1))
        .tint(window.used >= 0.85 ? .red : window.used >= 0.6 ? .orange : .accentColor)
        .accessibilityHidden(true)
      if let resets = window.resets {
        Text("Resets \(date(resets).formatted(date: .abbreviated, time: .shortened))").font(.caption).foregroundStyle(.secondary)
      } else {
        Text(window.said.map { "Resets \($0)" } ?? "Reset time not known").font(.caption).foregroundStyle(.secondary)
      }
    }
  }

  private func cost(_ totals: Totals) -> String {
    totals.cost.map(money) ?? "No price"
  }

  private func date(_ seconds: Int) -> Date {
    Date(timeIntervalSince1970: TimeInterval(seconds))
  }
}

/// The settings of the computer, which the phone only reads.
struct HostSettingsScreen: View {
  let host: HostSummary

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session

  var body: some View {
    List {
      Section {
        ProfilePicker(host: host)
        ProblemNote(problem: host.problem)
      } footer: {
        Text("Change these in Settings on your computer. Appearance and shortcuts are set on each device for itself.")
      }
      if let settings = host.settings {
        assistant(settings.assistant)
        general(settings.general)
        Section("Language servers") {
          ForEach(settings.languages) { language in
            LabeledContent(language.name, value: language.status)
          }
        }
      } else if host.problem == nil {
        ProgressView().frame(maxWidth: .infinity)
      }
    }
    .navigationTitle("Computer settings")
    .refreshable { await host.readSettings(from: session) }
    .task(id: Reading(profile: host.profile, reload: model.reload)) { await host.readSettings(from: session) }
  }

  private struct Reading: Equatable {
    let profile: String?
    let reload: Int
  }

  private func assistant(_ assistant: HostSettings.Assistant) -> some View {
    Section("New conversations") {
      LabeledContent("Assistant", value: assistant.name ?? "None")
      LabeledContent("Permissions", value: assistant.mode ?? "Default")
      state("Plan first", assistant.plan)
      state("Shown as conversations", assistant.conversations)
    }
  }

  private func general(_ general: HostSettings.General) -> some View {
    Section("Behavior") {
      LabeledContent("Keep awake", value: ["agent": "While an assistant works", "on": "While the app is open"][general.keepAwake] ?? "Off")
      state("Confirm before quitting", general.confirmQuit)
      state("Check for updates", general.checkUpdates)
      state("Save files automatically", general.autoSave)
      state("Shell integration", general.shellIntegration)
      state("Keep terminals running", general.persistentTerminals)
      state("Branch after a turn", general.branchAfterTurn)
      state("Merge after a turn", general.mergeAfterTurn)
      state("Comment on issues", general.commentOnIssues)
      state("Verify issues", general.verifyIssues)
    }
  }

  private func state(_ title: String, _ on: Bool) -> some View {
    LabeledContent(title, value: on ? "On" : "Off")
  }
}

/// How this device looks, which is its own choice and not the computer's.
enum Appearance: String, CaseIterable {
  case system, light, dark

  /// Where the choice is kept on the device.
  static let key = "appearance"

  var title: String { rawValue.capitalized }

  /// Nil follows the device.
  var scheme: ColorScheme? {
    switch self {
    case .system: nil
    case .light: .light
    case .dark: .dark
    }
  }
}

/// The keyboard shortcuts of this app, which are its own and not the computer's.
struct ShortcutsScreen: View {
  var body: some View {
    List {
      LabeledContent("Activity, Code, Git, Terminal", value: "⌘1 – ⌘4")
      LabeledContent("New conversation", value: "⌘N")
      LabeledContent("Read again", value: "⌘R")
      LabeledContent("Send", value: "⌘↩")
    }
    .navigationTitle("Keyboard shortcuts")
  }
}
