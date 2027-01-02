import ActivityKit
import RemoteCore
import SwiftUI
import WidgetKit

/// The widget extension, which only draws the Live Activity of ongoing work.
@main
struct WorkWidgets: WidgetBundle {
  var body: some Widget {
    WorkActivity()
  }
}

/// Counts only: no title, project or text is shown on the lock screen.
struct WorkActivity: Widget {
  var body: some WidgetConfiguration {
    ActivityConfiguration(for: WorkAttributes.self) { context in
      Label {
        VStack(alignment: .leading) {
          Text(headline(context.state)).font(.headline)
          Text(context.isStale ? String(localized: "May be out of date") : detail(context.state)).font(.subheadline).foregroundStyle(.secondary)
        }
      } icon: {
        Image(systemName: icon(context))
      }
      .padding()
      .widgetURL(link)
    } dynamicIsland: { context in
      DynamicIsland {
        DynamicIslandExpandedRegion(.center) {
          Text(headline(context.state)).font(.headline)
          Text(context.isStale ? String(localized: "May be out of date") : detail(context.state)).font(.subheadline)
        }
      } compactLeading: {
        Image(systemName: icon(context))
      } compactTrailing: {
        Text("\(context.state.waiting > 0 ? context.state.waiting : context.state.working)")
      } minimal: {
        Image(systemName: icon(context))
      }
      .widgetURL(link)
    }
  }

  private func headline(_ state: WorkState) -> String {
    if state.waiting > 0 { return String(localized: "Waiting for your answer") }
    return state.working > 0 ? String(localized: "Working") : String(localized: "Work finished")
  }

  private func detail(_ state: WorkState) -> String {
    String(localized: "\(state.working) working, \(state.waiting) waiting")
  }

  private func icon(_ context: ActivityViewContext<WorkAttributes>) -> String {
    if context.isStale { return "questionmark.circle" }
    if context.state.waiting > 0 { return "exclamationmark.bubble" }
    return context.state.working > 0 ? "gearshape.2" : "checkmark.circle"
  }

  /// Opens the list of conversations.
  private var link: URL? {
    (Bundle.main.object(forInfoDictionaryKey: "LinkScheme") as? String).flatMap { URL(string: "\($0)://open/activity") }
  }
}
