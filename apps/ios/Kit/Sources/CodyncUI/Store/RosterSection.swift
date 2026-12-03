import CodyncKit
import Foundation

/// A user-made section's heading in a computer's roster ("Work"): how many of its bots it lists,
/// the highest dot of their chats (shown while it's folded) and whether it's folded on this device.
public struct RosterSection: Sendable {
    public let name: String
    public let count: Int
    public let dot: NotificationDot?
    public let folded: Bool

    public init(name: String, count: Int, dot: NotificationDot?, folded: Bool) {
        self.name = name
        self.count = count
        self.dot = dot
        self.folded = folded
    }

    /// Section names as the roster lists them: the way the user's language sorts ("İş" in Turkish),
    /// "work" before "Work", digits one by one ("Sprint 10" before "Sprint 2"), as every client does.
    public static func sorted(_ names: some Sequence<String>) -> [String] {
        names.sorted(by: inOrder)
    }

    /// Whether `a` comes before `b` in that order; the same comparison sorts bot names (`HiddenRoster`).
    public static func inOrder(_ a: String, _ b: String) -> Bool {
        let order = a.localizedCompare(b)
        return order == .orderedSame ? a < b : order == .orderedAscending
    }

    /// The section a typed name names: trimmed, nil when nothing but whitespace or control
    /// characters was typed (the host would clear the section or refuse it).
    public static func name(typed: String) -> String? {
        let name = typed.trimmingCharacters(in: .whitespacesAndNewlines.union(.controlCharacters))
        return name.isEmpty ? nil : name
    }

    /// The most Unicode scalars a section name may have, as the host counts them.
    static let maxNameLength = 40

    /// What a name box may hold: at most `maxNameLength` scalars; a name within that (one the host
    /// accepted) is never cut.
    public static func limited(_ typed: String) -> String {
        typed.unicodeScalars.count > maxNameLength
            ? String(String.UnicodeScalarView(typed.unicodeScalars.prefix(maxNameLength))) : typed
    }

    /// This device's folded sections after it renames section `from` to `to` (nil removes it): a
    /// folded `from` stays folded as `to`, so a merge folds the section it joins; an unfolded one
    /// changes nothing.
    public static func folds(_ folded: Set<String>, renaming from: String, to: String?) -> Set<String> {
        guard folded.contains(from) else { return folded }
        var names = folded
        names.remove(from)
        if let to { names.insert(to) }
        return names
    }

    /// Taking back the refused moves `refused` (desktop `restoredBots` and `chainedMoves`): each bot
    /// still in the section its move put it in (`sections`: each bot's, if it's in one) goes back
    /// to where that move began, as `pending` (oldest first) has it now. A bot moved since (here or on
    /// another device) keeps its newer section. Each later pending move of the same bot that began
    /// where a refused one put it now begins where that one did, so taking it back too lands where
    /// the computer still has the bot.
    static func takeBack(_ refused: Set<UUID>, pending: inout [SectionMove],
                         sections: [String: String]) -> [(bot: String, section: String?)] {
        var back: [(bot: String, section: String?)] = []
        for i in pending.indices where refused.contains(pending[i].id) {
            let move = pending[i]
            if sections[move.bot] == move.to { back.append((move.bot, move.from)) }
            for later in pending.indices.dropFirst(i + 1) where pending[later].bot == move.bot && pending[later].from == move.to {
                pending[later].from = move.from
            }
        }
        return back
    }

    /// This device's folded sections after the computer refused a rename that changed them from
    /// `before` to `set`: `before` again, unless they changed since (a section folded meanwhile).
    public static func folds(_ current: Set<String>, refused set: Set<String>, before: Set<String>) -> Set<String> {
        current == set ? before : current
    }

    /// A computer's roster (in `BotStore.roster` order) as the rows on screen: the pinned bots, then
    /// each section by name with its bots (none while folded), then the bots in no section, under the
    /// "Bots" label when there are sections. A pinned bot shows only on top, whatever its section;
    /// every part keeps the roster's order. `byStatus` (Group by status): the bots in no section under
    /// a heading per status group (`Bot.statusGroup`), each group in the roster's order, empty ones left out.
    public static func lines<Item>(_ roster: [Item], folded: Set<String>, order: [String] = [], byStatus: Bool = false,
                                   bot: (Item) -> Bot) -> [RosterSectionLine<Item>] {
        var pinned: [Item] = [], loose: [Item] = [], bySection: [String: [Item]] = [:]
        for item in roster {
            let placed = bot(item)
            if placed.pinned {
                pinned.append(item)
            } else if let name = placed.section {
                bySection[name, default: []].append(item)
            } else {
                loose.append(item)
            }
        }
        var lines = pinned.map { RosterSectionLine.bot($0) }
        let available = sorted(bySection.keys) + (loose.isEmpty ? [] : [""])
        let names = ComputerOrder(ids: order).orderedIDs(available)
        for name in names {
            if name.isEmpty {
                if !bySection.isEmpty { lines.append(.label) }
                lines += byStatus ? statusLines(loose, bot: bot) : loose.map { RosterSectionLine.bot($0) }
                continue
            }
            let items = bySection[name] ?? []
            let isFolded = folded.contains(name)
            let section = RosterSection(name: name, count: items.count, dot: items.highestDot { bot($0).dot }, folded: isFolded)
            lines.append(.header(section))
            if !isFolded { lines += items.map { RosterSectionLine.bot($0) } }
        }
        return lines
    }

    /// The bots in no section by status group, in `rosterGroups`' order: each group's heading with its count, then its
    /// bots in the roster's order.
    private static func statusLines<Item>(_ loose: [Item], bot: (Item) -> Bot) -> [RosterSectionLine<Item>] {
        rosterGroups.flatMap { group -> [RosterSectionLine<Item>] in
            let items = loose.filter { bot($0).statusGroup == group }
            return items.isEmpty ? [] : [.status(group, count: items.count)] + items.map { .bot($0) }
        }
    }

    /// Group by status's groups in the Bots list: needs you, unread, working, idle.
    static let rosterGroups: [StatusGroup] = [.needsYou, .unread, .working, .rest]

    /// A computer's bots in the order `lines` shows them, the ones in a folded section included: what a view of
    /// every bot lists (all bots' work, Search, which keeps the ones whose name has `query`).
    public static func onScreen<Item>(_ roster: [Item], order: [String] = [], matching query: String = "", bot: (Item) -> Bot) -> [Item] {
        let items = lines(roster, folded: [], order: order, bot: bot).compactMap { if case let .bot(item) = $0 { item } else { nil } }
        return query.isEmpty ? items : items.filter { bot($0).name.localizedStandardContains(query) }
    }
}

/// A section change shown before the computer took it: bot `bot` from section `from` to `to` (nil:
/// none); `id` tells it from another move of the same bot.
struct SectionMove: Sendable {
    let id = UUID()
    let bot: String
    var from: String?
    let to: String?
}

/// One row of a computer's roster split into sections; `label` is the "Bots" label over the bots in none, `status` a
/// Group by status heading over some of them.
public enum RosterSectionLine<Item> {
    case header(RosterSection)
    case label
    case status(StatusGroup, count: Int)
    case bot(Item)
}

extension Bot {
    /// Whether the user can drag this bot past `other`: the same `band`, where pinned bots share
    /// the top whatever their sections; the rest move within their own section, or among the bots
    /// in none (`byStatus`: of the same status group).
    func isRosterPeer(of other: Bot, byStatus: Bool = false) -> Bool {
        band == other.band && (pinned || section == other.section)
            && (!byStatus || pinned || section != nil || statusGroup == other.statusGroup)
    }
}
