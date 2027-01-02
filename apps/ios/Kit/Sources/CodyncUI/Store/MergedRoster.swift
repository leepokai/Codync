import CodyncKit

/// The Bots list with Group by computer off: one order across computers (desktop `merged-roster.ts`).
/// Each host keeps the order of its own bots (synced to every device); this device keeps only how the
/// computers' bots interleave, as a saved list of `computer/bot` keys read, group by group (`isRosterPeer`),
/// as a pattern of computer slots. Within a group, filtered to one computer, the merged list is always that
/// computer's own order, so grouping again shows each host's order. A drag in one computer's bots goes
/// through the same moves.
public enum MergedRoster {
    /// The merged list's key where a computer's id would be (`RosterSectionOrder`, a section's lines).
    public static let scope: ComputerID = "*"
    /// The `@AppStorage` key of this device's interleaving: keys one per line.
    public static let storageKey = "mergedBotOrder"

    public static func key(_ ref: BotReference) -> String { "\(ref.computerId)/\(ref.botId)" }

    /// The saved keys as stored (`storageKey`).
    public static func saved(_ stored: String) -> [String] { stored.split(separator: "\n").map(String.init) }

    /// What this device stores after a drag that left the list as `items`: their keys take the slots `stored`
    /// gave the list's computers, so a computer filtered out of the list keeps its place among them.
    public static func stored(_ items: [RosterItem], over stored: String) -> String {
        let listed = Set(items.map(\.ref.computerId))
        var next = items.map { key($0.ref) }.makeIterator()
        let kept = saved(stored).compactMap { listed.contains(String($0.prefix { $0 != "/" })) ? next.next() : $0 }
        return (kept + IteratorSequence(next)).joined(separator: "\n")
    }

    /// `items` (computer by computer, each in its host's order) as one list, drag group by drag group in a fixed
    /// order (pinned bots first, as every host sorts them), each group interleaved apart. Each slot `saved` gives a
    /// computer takes that computer's next bot of the group. A bot the saved list doesn't account for (new, or from
    /// a computer that came online) goes after its computer's last bot of the group, else at its end.
    public static func merged(_ items: [RosterItem], saved: [String]) -> [RosterItem] {
        Dictionary(grouping: items) { group($0.bot) }.sorted { $0.key < $1.key }.flatMap { interleaved($0.value, saved: saved) }
    }

    /// A drag group (`isRosterPeer`) as a key that sorts the groups: its band, then its section, a band's bots in
    /// none last.
    private static func group(_ bot: Bot) -> String {
        "\(bot.band)" + ((bot.pinned ? nil : bot.section).map { "0" + $0 } ?? "1")
    }

    private static func interleaved(_ items: [RosterItem], saved: [String]) -> [RosterItem] {
        var queues: [ComputerID: ArraySlice<RosterItem>] = [:]
        var computers: [ComputerID] = []
        for item in items {
            if queues[item.ref.computerId] == nil { computers.append(item.ref.computerId) }
            queues[item.ref.computerId, default: []].append(item)
        }
        let known = Dictionary(items.map { (key($0.ref), $0.ref.computerId) }) { first, _ in first }
        var merged: [RosterItem] = []
        var seen = Set<String>()
        for key in saved where seen.insert(key).inserted {
            if let computer = known[key], let next = queues[computer]?.popFirst() { merged.append(next) }
        }
        for computer in computers {
            guard let rest = queues[computer], !rest.isEmpty else { continue }
            let last = merged.lastIndex { $0.ref.computerId == computer }
            merged.insert(contentsOf: rest, at: last.map { $0 + 1 } ?? merged.count)
        }
        return merged
    }

    /// What each computer's host is told (`BotStore.reorder`): its order (`current`) with each drag group's bots in
    /// the order `items` gives them, in the places that group has there, so its other bots keep theirs.
    public static func computerOrders(_ items: [RosterItem], current: (ComputerID) -> [String]) -> [ComputerID: [String]] {
        var queues: [String: ArraySlice<String>] = [:]
        var groups: [String: String] = [:]
        for item in items {
            let slot = "\(item.ref.computerId)/\(group(item.bot))"
            groups[key(item.ref)] = slot
            queues[slot, default: []].append(item.ref.botId)
        }
        return Dictionary(uniqueKeysWithValues: Set(items.map(\.ref.computerId)).map { computer in
            (computer, current(computer).map { id in groups["\(computer)/\(id)"].flatMap { queues[$0]?.popFirst() } ?? id })
        })
    }

    /// Whether `items`, once each host has its bots' order (its pinned ones first), reads back as they are: a
    /// drop that doesn't (`bot_drag_refused`) springs back.
    public static func holds(_ items: [RosterItem]) -> Bool {
        var computers: [ComputerID] = []
        for item in items where !computers.contains(item.ref.computerId) { computers.append(item.ref.computerId) }
        let hosts = computers.flatMap { computer in
            [0, 1].flatMap { band in items.filter { $0.ref.computerId == computer && $0.bot.band == band } }
        }
        return merged(hosts, saved: items.map { key($0.ref) }).map(\.ref) == items.map(\.ref)
    }

    /// The list after a drop of `moved` where `order` (the bots on screen, top first) puts it among the
    /// bots it moves with (`isRosterPeer`, whichever computer they're on); every other bot keeps its place.
    /// Dropped among others (another section, the pinned bots), it goes first or last of its own. Nil
    /// unless `order` holds all of them (search, a folded section). `byStatus` (Group by status: a bot's group): only its
    /// status group's bots move, among their own places in `list`, so the groups never reach the order kept.
    public static func dropping(_ moved: BotReference, in order: [BotReference], list: [RosterItem],
                                byStatus: ((RosterItem) -> StatusGroup)? = nil) -> [RosterItem]? {
        guard let item = list.first(where: { $0.ref == moved }) else { return nil }
        let isPeer = { self.isPeer($0, of: item, byStatus: byStatus) }
        let peers = Dictionary(list.filter(isPeer).map { ($0.ref, $0) }) { first, _ in first }
        let placed = order.compactMap { peers[$0] }
        guard placed.count == peers.count, Set(placed.map(\.ref)).count == peers.count else { return nil }
        var next = placed.makeIterator()
        return list.map { isPeer($0) ? next.next() ?? $0 : $0 }
    }

    private static func isPeer(_ item: RosterItem, of other: RosterItem, byStatus group: ((RosterItem) -> StatusGroup)?) -> Bool {
        guard item.bot.isRosterPeer(of: other.bot) else { return false }
        guard let group, !item.bot.pinned, item.bot.section == nil else { return true }
        return group(item) == group(other)
    }

    /// One place up (-1) or down (+1) among the bots it moves with (VoiceOver's Move up / Move down), as they stand in
    /// `shown` (the bots on screen, top first: an open list keeps its rows, `HeldRows`), one it doesn't show after them.
    public static func moving(_ moved: BotReference, by offset: Int, in list: [RosterItem], shown: [BotReference] = [],
                              byStatus: ((RosterItem) -> StatusGroup)? = nil) -> [RosterItem]? {
        guard let item = list.first(where: { $0.ref == moved }) else { return nil }
        let places = Dictionary(shown.enumerated().map { ($0.element, $0.offset) }) { first, _ in first }
        var peers = list.filter { isPeer($0, of: item, byStatus: byStatus) }.map(\.ref).enumerated()
            .sorted { (places[$0.element] ?? .max, $0.offset) < (places[$1.element] ?? .max, $1.offset) }.map(\.element)
        guard let i = peers.firstIndex(of: moved), peers.indices.contains(i + offset) else { return nil }
        peers.swapAt(i, i + offset)
        return dropping(moved, in: peers, list: list, byStatus: byStatus)
    }
}

public extension AccountStore {
    /// The bots of `computers` as one list, in this device's interleaving (`MergedRoster.storageKey`).
    func mergedRoster(_ computers: Set<ComputerID>, stored: String) -> [RosterItem] {
        MergedRoster.merged(roster(of: computers), saved: MergedRoster.saved(stored))
    }

    /// Tells each computer its bots' order in `items` (a host given the order it has sends nothing).
    func reorder(_ items: [RosterItem]) {
        let current = { (computer: ComputerID) in self.store(for: computer)?.roster.map(\.id) ?? [] }
        for (computer, ids) in MergedRoster.computerOrders(items, current: current) { store(for: computer)?.reorder(ids) }
    }

    /// Renames or removes (nil) section `name` on each of `stores`; whether all of them took it.
    func renameSection(_ name: String, to newName: String?, on stores: [BotStore]) async -> Bool {
        await withTaskGroup(of: Bool.self) { group in
            for store in stores { group.addTask { await store.renameSection(from: name, to: newName) } }
            var all = true
            for await took in group { all = all && took }
            return all
        }
    }
}
