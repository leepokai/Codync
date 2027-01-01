import Foundation

/// The line under a card's name on the phones' More tab: what would make somebody open it (Android
/// `MoreLine`), in the app's language.
public struct MoreLine: Equatable, Sendable {
    public let text: String
    /// Something behind the card waits for the user.
    public let needsYou: Bool

    public init(_ text: String, needsYou: Bool = false) {
        self.text = text
        self.needsYou = needsYou
    }

    /// A run that waits for an approval comes before how many workflows there are.
    public static func workflows(_ workflows: [WorkflowSummary]) -> MoreLine {
        waiting(workflows.count(where: \.needsYou))
            ?? MoreLine(workflows.isEmpty ? L10n.tr("No workflows yet") : "\(workflows.count)")
    }

    /// Every computer's open browsers.
    public static func browsers(_ open: [BrowserState.Open]) -> MoreLine {
        waiting(open.count(where: \.needsYou))
            ?? (open.isEmpty ? MoreLine(L10n.tr("No open browsers")) : counting("{count} open", open.count))
    }

    /// A computer in two of the networks counts once.
    public static func network(_ view: NetworkView?) -> MoreLine {
        let computers = Dictionary((view?.networks ?? []).flatMap { $0.computers ?? [] }.map { ($0.id, $0.me || $0.online) }) { $0 || $1 }
        guard !computers.isEmpty else { return MoreLine(L10n.tr("No network yet")) }
        return MoreLine(L10n.fill(L10n.tr("{online} of {count} online"),
                                       ["online": "\(computers.values.count { $0 })", "count": "\(computers.count)"]))
    }

    /// The connectors and skills added to the computer.
    public static func marketplace(installed count: Int) -> MoreLine {
        count == 0 ? MoreLine(L10n.tr("Nothing installed")) : counting("{count} installed", count)
    }

    private static func waiting(_ count: Int) -> MoreLine? {
        count == 0 ? nil : counting(count == 1 ? "{count} needs you" : "{count} need you", count, needsYou: true)
    }

    private static func counting(_ phrase: String, _ count: Int, needsYou: Bool = false) -> MoreLine {
        MoreLine(L10n.fill(L10n.tr(phrase), ["count": "\(count)"]), needsYou: needsYou)
    }
}
