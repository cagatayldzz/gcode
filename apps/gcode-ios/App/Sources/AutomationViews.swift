import RemoteCore
import SwiftUI

/// How often the automations are read again while they are on screen, so that a run is seen to start and end.
private let lookEvery = Duration.seconds(5)

/// The computer's scheduled tasks in a list, beside the chosen one.
struct AutomationsView: View {
  @Environment(AppModel.self) private var model

  var body: some View {
    @Bindable var model = model
    Split(selection: $model.navigation.automation, empty: String(localized: "Pick an automation")) {
      RemoteContent(request: .automations, every: lookEvery) { (list: AutomationList) in
        AutomationListView(list: list)
      }
      .themedScreen()
      .navigationTitle("Automations")
    } detail: { id in
      RemoteContent(request: .automations, every: lookEvery) { (list: AutomationList) in
        if let automation = list.automation(id) {
          AutomationDetailView(list: list, automation: automation)
        } else {
          ContentUnavailableView("No longer on your computer", systemImage: "calendar.badge.exclamationmark")
        }
      }
    }
  }
}

/// The automations, and the menu that makes a new one, blank or from a ready-made task.
private struct AutomationListView: View {
  let list: AutomationList

  @Environment(AppModel.self) private var model
  @State private var editing: AutomationForm?

  var body: some View {
    @Bindable var model = model
    List(selection: $model.navigation.automation) {
      if !list.on {
        SwitchedOffNote()
      }
      ForEach(list.automations) { automation in
        NavigationLink(value: automation.id) { AutomationRow(automation: automation) }
      }
      Section {
      } footer: {
        Text("Your computer keeps the schedule and runs these while its app is open, whether or not this phone is connected.")
      }
    }
    .overlay {
      if list.automations.isEmpty {
        ContentUnavailableView("No automations", systemImage: "calendar.badge.clock")
      }
    }
    .toolbar {
      ToolbarItem(placement: .topBarTrailing) {
        Menu("New automation", systemImage: "plus") {
          Button("Blank") { editing = AutomationForm(list: list, project: model.navigation.project) }
          Section("Templates") {
            ForEach(list.templates, id: \.self) { template in
              Button(template.name) { editing = AutomationForm(list: list, project: model.navigation.project, template: template) }
            }
          }
        }
        .disabled(!list.on || list.projects.isEmpty || list.agents.isEmpty)
      }
    }
    .sheet(item: $editing) { AutomationEditor(list: list, form: $0) }
  }
}

/// The form being written: of a saved automation, or of a new one without an id.
private struct AutomationForm: Identifiable {
  let automation: String?
  var draft: AutomationDraft
  var id: String { automation ?? "" }

  init(_ saved: Automation) {
    (automation, draft) = (saved.id, AutomationDraft(saved))
  }

  init(list: AutomationList, project: String?, template: AutomationList.Template? = nil) {
    (automation, draft) = (nil, AutomationDraft(list: list, project: project, template: template))
  }
}

private struct SwitchedOffNote: View {
  var body: some View {
    Label("Automations is switched off on your computer. Nothing here starts until it is on again.", systemImage: "info.circle")
      .font(.footnote)
      .foregroundStyle(.orange)
  }
}

private struct AutomationRow: View {
  let automation: Automation

  var body: some View {
    VStack(alignment: .leading, spacing: 2) {
      Text(automation.name).lineLimit(2)
      Text(state)
        .font(.caption)
        .foregroundStyle(automation.runs.first?.outcome == .failed ? .red : .secondary)
        .lineLimit(1)
    }
  }

  /// A failure is shown until a later run succeeds, so that a run nobody watched is not missed.
  private var state: String {
    if automation.state == .running { return String(localized: "Running…") }
    if automation.runs.first?.outcome == .failed { return String(localized: "Last run failed") }
    return nextRunText(automation)
  }
}

/// When it runs next on this phone's clock, or why it does not.
private func nextRunText(_ automation: Automation) -> String {
  switch automation.state {
  case .completed: String(localized: "Completed")
  case .paused: String(localized: "Paused")
  case .due: String(localized: "Due now")
  case .scheduled, .running: automation.nextRun.map { String(localized: "Next \(moment($0))") } ?? ""
  }
}

private func moment(_ seconds: UInt64, in zone: TimeZone = .current) -> String {
  var style = Date.FormatStyle(date: .abbreviated, time: .shortened)
  style.timeZone = zone
  return Date(timeIntervalSince1970: TimeInterval(seconds)).formatted(style)
}

/// The schedule in words, with the zone its time is meant in.
private func scheduleText(_ automation: Automation, computer: String) -> String {
  let zone = automation.zone.isEmpty ? String(localized: "computer's clock (\(computer))") : automation.zone
  let day = weekdays[min(max(automation.weekday, 0), weekdays.count - 1)]
  if automation.once { return String(localized: "Once at \(automation.time), \(zone)") }
  switch automation.every {
  case .minute: return String(localized: "Every minute")
  case .fiveMinutes: return String(localized: "Every 5 minutes")
  case .tenMinutes: return String(localized: "Every 10 minutes")
  case .fifteenMinutes: return String(localized: "Every 15 minutes")
  case .thirtyMinutes: return String(localized: "Every 30 minutes")
  case .hour: return String(localized: "Every hour")
  case .day: return String(localized: "Every day at \(automation.time), \(zone)")
  case .week: return String(localized: "Every \(day) at \(automation.time), \(zone)")
  }
}

/// Monday first, as the computer counts them.
private let weekdays = [String(localized: "Monday"), String(localized: "Tuesday"), String(localized: "Wednesday"), String(localized: "Thursday"), String(localized: "Friday"), String(localized: "Saturday"), String(localized: "Sunday")]

/// One automation: its schedule, what can be done with it and its runs.
private struct AutomationDetailView: View {
  let list: AutomationList
  let automation: Automation

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @State private var editing: AutomationForm?
  @State private var busy = false
  @State private var confirmingDelete = false

  var body: some View {
    List {
      if !list.on {
        SwitchedOffNote()
      }
      Section("Schedule") {
        Text(scheduleText(automation, computer: list.zone))
        LabeledContent("Next run", value: nextRunText(automation))
        // The same moment on the schedule's own clock, when that is not this phone's.
        if let next = automation.nextRun, let zone = scheduleZone(automation.zone, computer: list.zone),
          zone.identifier != TimeZone.current.identifier
        {
          LabeledContent("In \(zone.identifier)", value: moment(next, in: zone))
        }
        if let retry = automation.retryAt {
          LabeledContent("Retry", value: moment(retry))
        }
        if !automation.completed {
          Toggle("Enabled", isOn: Binding(get: { automation.enabled }, set: { toggle($0) }))
            .disabled(busy || !list.on)
        }
        Button("Run now", systemImage: "play") { run() }
          .disabled(busy || !list.on || automation.state == .running)
      }
      Section("Task") {
        LabeledContent("Project", value: automation.projectName)
        LabeledContent("Agent", value: automation.agentName)
        Text(automation.prompt)
      }
      Section("Runs") {
        if automation.runs.isEmpty {
          Text("No runs yet").foregroundStyle(.secondary)
        }
        ForEach(automation.runs, id: \.self) { run in
          if let conversation = run.conversation {
            Button {
              model.navigation.open(.thread(conversation))
            } label: {
              RunRow(run: run)
            }
            .accessibilityHint("Opens the conversation of this run")
          } else {
            RunRow(run: run)
          }
        }
      }
      // A computer that cannot delete is not offered it.
      if session.supports(.deleteAutomation) {
        Section {
          Button("Delete automation", systemImage: "trash", role: .destructive) { confirmingDelete = true }
            .disabled(busy || !list.on)
        }
      }
    }
    // Deleting cannot be undone, so it is asked about first, as on the computer.
    .confirmationDialog("Delete “\(automation.name)”?", isPresented: $confirmingDelete, titleVisibility: .visible) {
      Button("Delete", role: .destructive) { delete() }
    } message: {
      Text("Conversations of earlier runs stay.")
    }
    .themedScreen()
    .navigationTitle(automation.name)
    .navigationBarTitleDisplayMode(.inline)
    .toolbar {
      ToolbarItem(placement: .topBarTrailing) {
        Button("Edit") { editing = AutomationForm(automation) }.disabled(!list.on)
      }
    }
    .sheet(item: $editing) { AutomationEditor(list: list, form: $0) }
  }

  private func toggle(_ enabled: Bool) {
    busy = true
    Task {
      await session.perform(.switchAutomation(id: automation.id, enabled: enabled))
      model.refresh()
      busy = false
    }
  }

  private func delete() {
    busy = true
    Task {
      if await session.perform(.deleteAutomation(id: automation.id)) {
        model.navigation.automation = nil
        model.refresh()
      }
      busy = false
    }
  }

  private func run() {
    busy = true
    Task {
      let thread = await session.run(automation: automation.id)
      model.refresh()
      busy = false
      if let thread { model.navigation.open(.thread(thread)) }
    }
  }
}

/// One line of the history: when it started, how it ended and how long it took.
private struct RunRow: View {
  let run: AutomationRun

  var body: some View {
    VStack(alignment: .leading, spacing: 2) {
      Text(moment(run.started))
      Text(outcome)
        .font(.caption)
        .foregroundStyle(run.outcome == .failed ? .red : .secondary)
    }
  }

  private var outcome: String {
    var said =
      switch run.outcome {
      case .running: String(localized: "Running…")
      case .succeeded: String(localized: "Succeeded")
      case .failed: String(localized: "Failed: \(run.reason)")
      }
    if let ended = run.ended, ended > run.started {
      said += " · \(Duration.seconds(Int(ended - run.started)).formatted(.units(width: .abbreviated)))"
    }
    if run.attempt > 1 { said += String(localized: " · try \(run.attempt)") }
    return said
  }
}

/// Writes a new automation or changes a saved one. The computer checks it and works out the next run.
private struct AutomationEditor: View {
  let list: AutomationList
  @State var form: AutomationForm

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @State private var saving = false

  var body: some View {
    NavigationStack {
      Form {
        Section {
          TextField("Title", text: $form.draft.name)
          TextField("What should the agent do each time?", text: $form.draft.prompt, axis: .vertical)
            .lineLimit(4...12)
        }
        Section {
          Picker("Project", selection: $form.draft.project) {
            ForEach(list.projects) { Text($0.name).tag($0.path) }
            // A saved one can name a project or an agent that is no longer offered; it stays until another is picked.
            if !list.projects.contains(where: { $0.path == form.draft.project }) {
              Text("Project not listed").tag(form.draft.project)
            }
          }
          Picker("Agent", selection: $form.draft.agent) {
            ForEach(list.agents) { Text($0.name).tag($0.id) }
            if !list.agents.contains(where: { $0.id == form.draft.agent }) {
              Text("\(form.draft.agent) (off)").tag(form.draft.agent)
            }
          }
        }
        schedule
      }
      .themedScreen()
      .navigationTitle(form.automation == nil ? "New automation" : "Edit automation")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("Save") { save() }.disabled(saving || !form.draft.isComplete)
        }
      }
      .failureAlert()
    }
  }

  private var schedule: some View {
    Section("Schedule") {
      Picker("Repeats", selection: repeats) {
        Text("Once").tag(Frequency?.none)
        Text("Every minute").tag(Frequency?.some(.minute))
        Text("Every 5 minutes").tag(Frequency?.some(.fiveMinutes))
        Text("Every 10 minutes").tag(Frequency?.some(.tenMinutes))
        Text("Every 15 minutes").tag(Frequency?.some(.fifteenMinutes))
        Text("Every 30 minutes").tag(Frequency?.some(.thirtyMinutes))
        Text("Every hour").tag(Frequency?.some(.hour))
        Text("Every day").tag(Frequency?.some(.day))
        Text("Every week").tag(Frequency?.some(.week))
      }
      if repeats.wrappedValue == .week {
        Picker("Day", selection: $form.draft.weekday) {
          ForEach(weekdays.indices, id: \.self) { Text(weekdays[$0]).tag($0) }
        }
      }
      // One that repeats within a day counts from when it is saved.
      if repeats.wrappedValue?.withinDay != true {
        // The picker holds a time of day only, so it works in a zone without clock changes.
        DatePicker("Time", selection: time, displayedComponents: .hourAndMinute)
          .environment(\.timeZone, .gmt)
        NavigationLink {
          TimeZonePicker(selection: $form.draft.zone, computer: list.zone)
        } label: {
          LabeledContent("Time zone", value: form.draft.zone.isEmpty ? String(localized: "Computer's clock") : form.draft.zone)
        }
      }
    }
  }

  /// One choice for a single run and the periods; nil stands for the single run.
  private var repeats: Binding<Frequency?> {
    Binding(
      get: { form.draft.once ? nil : form.draft.every },
      set: {
        form.draft.once = $0 == nil
        form.draft.every = $0 ?? .day
      })
  }

  /// The written `HH:MM` as a moment of the first day of 1970 in GMT, and back.
  private var time: Binding<Date> {
    Binding(
      get: {
        let parts = form.draft.time.split(separator: ":").compactMap { Int($0) }
        return Date(timeIntervalSince1970: TimeInterval(parts.count == 2 ? parts[0] * 3600 + parts[1] * 60 : 0))
      },
      set: {
        let minutes = Int($0.timeIntervalSince1970) / 60 % (24 * 60)
        form.draft.time = String(format: "%02d:%02d", minutes / 60, minutes % 60)
      })
  }

  private func save() {
    saving = true
    Task {
      if await session.perform(.saveAutomation(id: form.automation, draft: form.draft)) {
        model.refresh()
        dismiss()
      }
      saving = false
    }
  }
}

/// The time zones by name, with the computer's own clock first.
private struct TimeZonePicker: View {
  @Binding var selection: String
  let computer: String

  @Environment(\.dismiss) private var dismiss
  @State private var query = ""

  var body: some View {
    List {
      if query.isEmpty {
        row(String(localized: "Computer's clock (\(computer))"), "")
      }
      ForEach(TimeZone.knownTimeZoneIdentifiers.filter { query.isEmpty || $0.localizedCaseInsensitiveContains(query) }, id: \.self) {
        row($0, $0)
      }
    }
    .searchable(text: $query)
    .themedScreen()
    .navigationTitle("Time zone")
  }

  private func row(_ title: String, _ zone: String) -> some View {
    Button {
      selection = zone
      dismiss()
    } label: {
      HStack {
        Text(title).foregroundStyle(.primary)
        Spacer()
        if selection == zone {
          Image(systemName: "checkmark").accessibilityLabel("Selected")
        }
      }
    }
  }
}
