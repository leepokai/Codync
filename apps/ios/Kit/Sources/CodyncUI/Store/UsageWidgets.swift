import CodyncKit
import WidgetKit

/// All four timelines read the same last active computer's cached report.
public enum UsageWidgets {
    static let kinds = ["CodyncUsage", "CodyncProviderUsage", "CodyncClaudeUsage", "CodyncCodexUsage"]

    public static func reload() {
        reload(using: reloadKind)
    }

    static func reloadKind(_ kind: String) {
        WidgetCenter.shared.reloadTimelines(ofKind: kind)
    }

    static func reload(using notify: (String) -> Void) {
        for kind in kinds { notify(kind) }
    }

    public static func select(_ id: ComputerID, in storage: SharedStore.Context) {
        select(id, in: storage, activeContext: SharedStore.activeContext, reloadKind: reloadKind)
    }

    static func select(_ id: ComputerID, in storage: SharedStore.Context,
                       activeContext: SharedStore.Context, reloadKind: (String) -> Void) {
        guard storage.lastComputerId != id else { return }
        storage.lastComputerId = id
        if storage.id == activeContext.id { reload(using: reloadKind) }
    }
}
