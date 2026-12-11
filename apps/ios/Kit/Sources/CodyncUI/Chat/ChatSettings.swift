import CodyncKit
import SwiftUI

/// A device preference: the working pill unfolds the turn's thinking and steps. Off (the default) keeps the chat to its
/// messages.
enum ThinkingDetails {
    static let storageKey = "showThinkingDetails"
}

/// A device preference: the chats show routines' run lines (`Entry.isRoutineStatus`). On by default.
enum RoutineRuns {
    static let storageKey = "showRoutineRuns"
}

/// Settings › Chat: what this device's chats show, the working pill's thinking and steps and routines' run lines.
public struct ChatSettings: View {
    @AppStorage(ThinkingDetails.storageKey) private var details = false
    @AppStorage(RoutineRuns.storageKey) private var routineRuns = true

    public init() {}

    public var body: some View {
        CardSection("Chat", footer: "Show thinking details lets you unfold a working bot's thinking and steps from its status in the chat. Turning off Show routine runs hides the line each routine run leaves in the chat; its reply and a failure that needs you still show. Only changes this device.") {
            Toggle(isOn: $details) { Text(L10n.tr("Show thinking details")) }
                .toggleStyle(.codync)
            Toggle(isOn: Binding(get: { routineRuns }, set: { on in
                routineRuns = on
                Analytics.shared.capture(.routineRunsShown(on: on))
            })) { Text(L10n.tr("Show routine runs")) }
                .toggleStyle(.codync)
                .accessibilityIdentifier("settings-routine-runs")
        }
    }
}
