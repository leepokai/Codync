import Foundation

/// The line under a card's name on the phones' Extensions page: what would make somebody open it (Android
/// `ExtensionLine`), in the app's language.
public struct ExtensionLine: Equatable, Sendable {
    public let text: String
    /// Something behind the card waits for the user.
    public let needsYou: Bool

    public init(_ text: String, needsYou: Bool = false) {
        self.text = text
        self.needsYou = needsYou
    }

    /// A run that waits for an approval comes before how many workflows there are.
    public static func workflows(_ workflows: [WorkflowSummary]) -> ExtensionLine {
        waiting(workflows.count(where: \.needsYou))
            ?? ExtensionLine(workflows.isEmpty ? L10n.tr("No workflows yet") : "\(workflows.count)")
    }

    /// Every computer's open browsers.
    public static func browsers(_ open: [BrowserState.Open]) -> ExtensionLine {
        waiting(open.count(where: \.needsYou))
            ?? (open.isEmpty ? ExtensionLine(L10n.tr("No open browsers")) : counting("{count} open", open.count))
    }

    /// A computer in two of the networks counts once.
    public static func network(_ view: NetworkView?) -> ExtensionLine {
        let computers = Dictionary((view?.networks ?? []).flatMap { $0.computers ?? [] }.map { ($0.id, $0.me || $0.online) }) { $0 || $1 }
        guard !computers.isEmpty else { return ExtensionLine(L10n.tr("No network yet")) }
        return ExtensionLine(L10n.fill(L10n.tr("{online} of {count} online"),
                                       ["online": "\(computers.values.count { $0 })", "count": "\(computers.count)"]))
    }

    /// The connectors and skills added to the computer.
    public static func marketplace(installed count: Int) -> ExtensionLine {
        count == 0 ? ExtensionLine(L10n.tr("Nothing installed")) : counting("{count} installed", count)
    }

    private static func waiting(_ count: Int) -> ExtensionLine? {
        count == 0 ? nil : counting(count == 1 ? "{count} needs you" : "{count} need you", count, needsYou: true)
    }

    private static func counting(_ phrase: String, _ count: Int, needsYou: Bool = false) -> ExtensionLine {
        ExtensionLine(L10n.fill(L10n.tr(phrase), ["count": "\(count)"]), needsYou: needsYou)
    }
}
