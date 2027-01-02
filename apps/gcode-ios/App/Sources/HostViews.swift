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
          Text(profile.open ? profile.name : String(localized: "\(profile.name) (no window open)")).tag(Optional(profile.id))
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
    .themedScreen()
    .navigationTitle("Usage")
    .refreshable { await host.readUsage(from: session) }
    .failureAlert()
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
        String(localized: "Costs are estimates at list prices, read from the session logs of your computer. They are not a bill.")
          + ((usage.total?.unpriced ?? 0) > 0 ? String(localized: " \(short(usage.total?.unpriced ?? 0)) tokens of models without a price are left out.") : ""))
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
        LabeledContent("Cost and tokens", value: String(localized: "Not available"))
      }
      if !account.chosen && host.settings?.editable == true && session.supports(.changeSetting) {
        Button("Use for new conversations") {
          Task {
            await session.perform(.changeSetting(profile: host.profile, setting: "account", value: .text(account.id)))
            await host.readSettings(from: session)
            await host.readUsage(from: session)
          }
        }
      }
    } header: {
      Text("\(account.assistant) · \(account.account)\(account.chosen ? String(localized: " · In use") : "")")
    }
  }

  private func limit(_ window: LimitWindow) -> some View {
    VStack(alignment: .leading, spacing: 4) {
      LabeledContent(window.title, value: String(localized: "\(window.percent)% used"))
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
    totals.cost.map(money) ?? String(localized: "No price")
  }

  private func date(_ seconds: Int) -> Date {
    Date(timeIntervalSince1970: TimeInterval(seconds))
  }
}

/// The settings of the computer, changed from here once the computer allows it.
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
        Text(
          editable
            ? "Permission modes are changed on your computer. The account in use is picked under Usage and limits."
            : "To change these here, turn on “Let paired phones change settings” under Settings → Mobile on your computer.")
      }
      if let settings = host.settings {
        assistant(settings.assistant)
        general(settings.general)
        if session.supports(.backupStatus) { BackupSection() }
        Section("Language servers") {
          ForEach(settings.languages) { language in
            if editable {
            Toggle(isOn: Binding(get: { language.enabled }, set: { change("language:\(language.family)", .flag($0)) })) {
              VStack(alignment: .leading) {
                Text(language.name)
                Text(language.status).font(.caption).foregroundStyle(.secondary)
              }
            }
          } else {
            LabeledContent(language.name, value: language.status)
          }
          }
        }
      } else if host.problem == nil {
        ProgressView().frame(maxWidth: .infinity)
      }
    }
    .themedScreen()
    .navigationTitle("Computer settings")
    .failureAlert()
    .refreshable { await host.readSettings(from: session) }
    .task(id: Reading(profile: host.profile, reload: model.reload)) { await host.readSettings(from: session) }
  }

  private struct Reading: Equatable {
    let profile: String?
    let reload: Int
  }

  private func assistant(_ assistant: HostSettings.Assistant) -> some View {
    Section("New conversations") {
      LabeledContent("Assistant", value: assistant.name ?? String(localized: "None"))
      LabeledContent("Permissions", value: assistant.mode ?? String(localized: "Default"))
      state(String(localized: "Plan first"), assistant.plan)
      state(String(localized: "Shown as conversations"), assistant.conversations)
    }
  }

  private var editable: Bool {
    host.settings?.editable == true && session.supports(.changeSetting)
  }

  private func general(_ general: HostSettings.General) -> some View {
    Group {
      Section("Behavior") {
        if editable {
          Picker("Keep awake", selection: Binding(get: { general.keepAwake }, set: { change("keep_awake", .text($0)) })) {
            Text("Off").tag("off")
            Text("While an assistant works").tag("agent")
            Text("While the app is open").tag("on")
          }
        } else {
          LabeledContent("Keep awake", value: ["agent": String(localized: "While an assistant works"), "on": String(localized: "While the app is open")][general.keepAwake] ?? String(localized: "Off"))
        }
        state(String(localized: "Confirm before quitting"), "confirm_quit", general.confirmQuit)
        state(String(localized: "Check for updates"), "check_updates", general.checkUpdates)
        state(String(localized: "Save files automatically"), "auto_save", general.autoSave)
        state(String(localized: "Shell integration"), "shell_integration", general.shellIntegration)
        state(String(localized: "Keep terminals running"), "persistent_terminals", general.persistentTerminals)
        state(String(localized: "Branch after a turn"), "branch_after_turn", general.branchAfterTurn)
        state(String(localized: "Merge after a turn"), "merge_after_turn", general.mergeAfterTurn)
        state(String(localized: "Comment on issues"), "comment_on_issues", general.commentOnIssues)
        state(String(localized: "Verify issues"), "verify_issues", general.verifyIssues)
      }
      if general.capTurn != nil {
        Section("Spending limits") {
          limit(String(localized: "One message"), "cap_turn", general.capTurn ?? 0)
          limit(String(localized: "One conversation"), "cap_thread", general.capThread ?? 0)
          limit(String(localized: "One workflow"), "cap_workflow", general.capWorkflow ?? 0)
        }
      }
    }
  }

  @ViewBuilder
  private func state(_ title: String, _ setting: String, _ on: Bool) -> some View {
    if editable {
      Toggle(title, isOn: Binding(get: { on }, set: { change(setting, .flag($0)) }))
    } else {
      state(title, on)
    }
  }

  private func state(_ title: String, _ on: Bool) -> some View {
    LabeledContent(title, value: on ? String(localized: "On") : String(localized: "Off"))
  }

  /// The choices of the computer's own page, with a value written by hand kept among them.
  @ViewBuilder
  private func limit(_ title: String, _ setting: String, _ tokens: Int) -> some View {
    let label = { (value: Int) in value == 0 ? String(localized: "Off") : short(value) }
    if editable {
      Picker(title, selection: Binding(get: { tokens }, set: { change(setting, .number($0)) })) {
        ForEach(Array(Set([0, 50_000, 200_000, 1_000_000, 5_000_000, 20_000_000, tokens])).sorted(), id: \.self) {
          Text(label($0)).tag($0)
        }
      }
    } else {
      LabeledContent(title, value: label(tokens))
    }
  }

  /// Asks the computer and reads again, so that what is shown is what holds there.
  private func change(_ setting: String, _ value: SettingValue) {
    Task {
      await session.perform(.changeSetting(profile: host.profile, setting: setting, value: value))
      await host.readSettings(from: session)
    }
  }
}

/// The computer's backups: how they stand, and making one now. The file stays on the computer.
private struct BackupSection: View {
  @Environment(Session.self) private var session
  @State private var status: BackupStatus?
  /// Raised after a backup was asked for, so that it is looked at again.
  @State private var asked = 0

  var body: some View {
    Section("Backup") {
      LabeledContent("Status", value: status?.words ?? "…")
      if session.supports(.backUpNow) {
        Button("Back up now", systemImage: "externaldrive") {
          Task {
            await session.perform(.backUpNow)
            asked += 1
          }
        }
        .disabled(status?.running != false)
      }
      if let interval = status?.interval, session.supports(.changeSetting) {
        Picker("Every", selection: setting("backup_interval", interval) { .text($0) }) {
          Text("Off").tag("off")
          Text("Day").tag("daily")
          Text("Week").tag("weekly")
        }
        Toggle("When the app quits", isOn: setting("backup_on_quit", status?.onQuit ?? false) { .flag($0) })
        Toggle("After changes", isOn: setting("backup_after_changes", status?.afterChanges ?? false) { .flag($0) })
        Toggle("Remind when old", isOn: setting("backup_remind", status?.remind ?? false) { .flag($0) })
      }
      if session.supports(.backup) {
        NavigationLink("Check and restore") { BackupToolsView() }
      }
    }
    .failureAlert()
    .task(id: asked) {
      repeat {
        if let answer = try? await session.read(.backupStatus, as: BackupStatus.self) { status = answer.value }
        guard status?.running == true else { return }
        try? await Task.sleep(for: .seconds(2))
      } while !Task.isCancelled
    }
  }

  /// A control of one backup choice: changing it writes it to the computer and reads the status again.
  private func setting<Value>(_ name: String, _ current: Value, as value: @escaping (Value) -> SettingValue) -> Binding<Value> {
    Binding(
      get: { current },
      set: { new in
        Task {
          await session.perform(.changeSetting(profile: nil, setting: name, value: value(new)))
          asked += 1
        }
      })
  }
}

/// How this device looks, which is its own choice and not the computer's.
enum Appearance: String, CaseIterable {
  case system, light, dark

  /// Where the choice is kept on the device.
  static let key = "appearance"

  var title: String {
    switch self {
    case .system: String(localized: "System")
    case .light: String(localized: "Light")
    case .dark: String(localized: "Dark")
    }
  }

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
    .themedScreen()
    .navigationTitle("Keyboard shortcuts")
  }
}
