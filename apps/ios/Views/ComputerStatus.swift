import CodyncKit
import CodyncUI
import SwiftUI

extension BotStore {
    /// One short line for a computer's connection, used next to its name.
    var statusText: String {
        if isUpdating { return "Updating…" }
        if isWaking { return "Waking the computer…" }
        if isAsleep { return "Sleeping · wakes when you message" }
        return switch connection {
        case .online where isCloudUpdating: "Updating…"
        case .online where mismatch != nil: "Needs update"
        case .online: "Online"
        case .connecting: "Connecting…"
        case .computerOffline where cloudHosting?.state == .failed: "Cloud computer failed"
        case let .computerOffline(lastSeen, _): lastSeen.map { "Offline · seen \(RelativeTime.day($0))" } ?? "Offline"
        case .offline where mismatch != nil: "Needs update"
        case .offline: "Can't reach"
        case let .unauthorized(message): message
        case .unpaired: "Not paired"
        }
    }

    /// Why nothing can be asked of the computer now, as `statusText` says it; nil while it answers.
    var outOfReach: String? { connection == .online && mismatch == nil ? nil : statusText }

    /// A workflow's run on it waits for the user: what the Extensions tab's dot and its computer menu's marks stand for.
    var runWaits: Bool { workflows.contains(where: \.needsYou) }
}

extension AccountStore {
    /// A computer's status line; one that's offline while its new identity is around says so.
    func statusText(_ store: BotStore) -> String {
        if case .unauthorized = store.connection { return store.statusText }
        return isStale(store.computer.id) ? "Older copy of this computer · \(store.statusText)" : store.statusText
    }

    /// What the bot list says beside the computer's name: nothing while it answers, or is asked for the first time.
    func trouble(_ store: BotStore) -> String? {
        switch store.connection {
        case .online where !store.isCloudUpdating && store.mismatch == nil, .connecting where !store.isUpdating && !store.isWaking: nil
        default: statusText(store)
        }
    }
}
