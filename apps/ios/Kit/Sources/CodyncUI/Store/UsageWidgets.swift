import CodyncKit
import WidgetKit

/// All four timelines read the same last active computer's cached report.
public enum UsageWidgets {
    static let kinds = ["CodyncUsage", "CodyncProviderUsage", "CodyncClaudeUsage", "CodyncCodexUsage"]

    public static func reload() {
        for kind in kinds { WidgetCenter.shared.reloadTimelines(ofKind: kind) }
    }

    public static func select(_ id: ComputerID, in storage: SharedStore.Context) {
        guard storage.lastComputerId != id else { return }
        storage.lastComputerId = id
        if storage.id == SharedStore.activeContext.id { reload() }
    }
}
