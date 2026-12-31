import CodyncKit
import CodyncUI
import SwiftUI

/// The item a lifted row carries (nothing): the system lets go of it when the drag or the
/// menu ends.
final class LiftItem: NSItemProvider {
    private let ended: @Sendable () -> Void

    init(ended: @escaping @Sendable () -> Void) {
        self.ended = ended
        super.init()
    }

    deinit { ended() }
}

/// One row in the roster: a computer's heading or a bot, which the user can drag, or the "Pinned" label over every shown
/// computer's pinned ones, a section's heading, the "Bots" label, a Group by status heading or the Hidden section's heading
/// and rows (`HiddenRoster`, which never move) on a computer, or on the merged list (`MergedRoster.scope`): its id carried
/// along, as `id` can't read the main-actor store.
enum RosterLine: Identifiable {
    case pinned
    case computer(ComputerID, BotStore)
    case section(RosterSection, ComputerID, BotStore)
    case label(ComputerID)
    case status(StatusGroup, Int, ComputerID)
    case bot(RosterItem, BotStore)
    case workflow(String, ComputerID, BotStore)
    case hidden(RosterSection, ComputerID)
    case hiddenBot(RosterItem, BotStore)

    var id: String {
        switch self {
        case .pinned: "pinned"
        case let .computer(id, _): "computer:\(id)"
        case let .section(section, computerId, _): "section:\(computerId):\(section.name)"
        case let .label(computerId): "label:\(computerId)"
        case let .status(group, _, computerId): "status:\(computerId):\(group.rawValue)"
        case let .bot(item, _): "bot:\(item.ref.computerId):\(item.bot.id)"
        case let .workflow(id, computerId, _): "workflow:\(computerId):\(id)"
        case let .hidden(_, computerId): "hidden:\(computerId)"
        case let .hiddenBot(item, _): "hidden-bot:\(item.ref.computerId):\(item.bot.id)"
        }
    }

    /// The computer a heading stands for.
    var computerId: ComputerID? {
        if case let .computer(id, _) = self { id } else { nil }
    }

    var sectionComputer: ComputerID? {
        switch self {
        case let .section(_, id, _), let .label(id): id
        default: nil
        }
    }

    func sectionName(on computer: ComputerID) -> String? {
        guard sectionComputer == computer else { return nil }
        return switch self {
        case let .section(section, _, _): section.name
        case .label: ""
        default: nil
        }
    }

    var botRef: BotReference? {
        if case let .bot(item, _) = self { item.ref } else { nil }
    }
}

struct NewTarget: Identifiable {
    enum Kind { case bot, group }
    let id = UUID()
    let kind: Kind
    let computerId: ComputerID
}

struct GroupTarget: Identifiable {
    let id = UUID()
    let computerId: ComputerID
    let group: Bot
}

struct EditTarget: Identifiable {
    let id = UUID()
    let computerId: ComputerID
    let draft: BotDraft
}

