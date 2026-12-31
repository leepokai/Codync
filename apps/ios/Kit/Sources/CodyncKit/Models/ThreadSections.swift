import Foundation

/// How the Threads tab groups what doesn't need the user (the desktop's `threadsGroup`): under the folder (or routine)
/// a thread works for, under its bot, under its computer, by status (`Item.statusGroup`), or not at all. One at a time.
public enum ThreadGrouping: String, CaseIterable, Sendable {
    case folder, bot, computer, status, none

    /// The key of the one group, by bot, of every computer's threads without a bot ("No bot"); the desktop's
    /// `NO_BOT_GROUP`.
    public static let noBotGroup = "bot:plain"
}

/// All bots' work as the Threads tab lists it, the desktop's `threadSections`: what needs the user on top, then the groups `grouping` makes (a folder a thread works in outside its bot's own, a worktree of it being the bot's; a
/// routine's runs; a group per bot in the roster's order, which is the bot list's, every computer's threads without a
/// bot in one; or one per computer, in the order the computers come; by status, `byStatus` instead), then the rest. Newest first inside each, or by when each last moved.
/// A plan thread is listed where its group puts it; inside a group its plans come before its other threads
/// (`Group.threads`, `Group.plans`).
public struct ThreadSections<Row> {
    public struct Item: Identifiable {
        public let of: Row
        public let task: WorkTask
        /// The row's bot and the task: task ids are only unique within a bot.
        public let id: String
        /// Whether its status shows (`WorkTask.statusShown`): its computer's *Show bot threads' status* for a thread
        /// a bot started.
        public let shown: Bool

        /// Its row's mark (`WorkTask.threadMark`).
        public var mark: ThreadMark? { task.threadMark(botStatus: shown) }

        /// Its place in Group by status, below Needs you (the desktop's `threadStatusGroup`): something unseen (a
        /// failed run too), working, waiting, else done; a status that doesn't show (`shown`) counts as done.
        public var statusGroup: StatusGroup {
            if task.dot == .unread || task.dot == .failed { return .unread }
            // An open plan waits for the user to start it: never done.
            if task.planOpen { return .waiting }
            guard shown else { return .rest }
            return switch task.status {
            case .working: .working
            case .waiting: .waiting
            default: .rest
            }
        }
    }

    public struct Group {
        public enum Kind: CaseIterable, Sendable { case folder, routine, bot, computer }

        public let key: String
        public let kind: Kind
        /// The folder's last name, the routine's, the bot's or the computer's.
        public let title: String
        /// Its plans, then its threads (`plans + threads`).
        public internal(set) var rows: [Item] = []
        /// Its threads that aren't plans.
        public var threads: [Item] { rows.filter { !$0.task.isPlan } }
        /// Its plan threads, which it lists first, apart above its other threads under a small Plans heading.
        public var plans: [Item] { rows.filter(\.task.isPlan) }

        /// The highest dot of the threads the user started in it.
        public var dot: NotificationDot? { rows.highestDot(\.task.dot) }

        /// What its heading shows while folded, and the row it comes from (the desktop's `foldedGroupMark`): the
        /// highest dot of the threads the user started, else the highest status mark its rows show (failed or
        /// stopped, then working; a bot-started thread's only while shown). Never a failed thread's mark as a fallback:
        /// one nobody can clear would stay for good.
        public var folded: (mark: ThreadMark, from: Item)? { Self.foldedMark(of: rows) }
        /// What its Plans heading shows while folded: `folded` over its plans.
        public var foldedPlans: (mark: ThreadMark, from: Item)? { Self.foldedMark(of: plans) }
        /// The key its Plans heading folds under, in the same set as its own.
        public var plansKey: String { "plans/\(key)" }

        private static func foldedMark(of rows: [Item]) -> (mark: ThreadMark, from: Item)? {
            for dot in [NotificationDot.needsYou, .failed, .unread] {
                if let from = rows.first(where: { $0.task.dot == dot }) { return (.dot(dot), from) }
            }
            // A row that needs the user with its status shown is under Needs you, never in a group.
            let statuses: [(WorkTask.Status, Set<WorkTask.Status>)] = [(.failed, [.failed, .stopped]), (.working, [.working])]
            for (shown, matching) in statuses {
                let from = rows.first { item in
                    guard case let .status(status) = item.mark else { return false }
                    return matching.contains(status)
                }
                if let from { return (.status(shown), from) }
            }
            return nil
        }
    }

    /// How it was grouped: by status, its headings count their rows.
    public let grouping: ThreadGrouping
    public private(set) var needsYou: [Item]
    public private(set) var groups: [Group]
    /// Grouped by status: each status group below Needs you that has rows, in `StatusGroup`'s order.
    public private(set) var byStatus: [(group: StatusGroup, rows: [Item])]
    public private(set) var recent: [Item]

    /// Every row listed.
    public var items: [Item] { needsYou + groups.flatMap(\.rows) + byStatus.flatMap(\.rows) + recent }

    /// `key` tells the rows apart, `computer` names a row's computer. `byActivity`: by when each last moved (ended, else
    /// started, else added) instead of when it was added. `botStatus`: whether a row's computer shows bot threads'
    /// status; a status that doesn't show isn't under Needs you and groups as done.
    public init(_ roster: [Row], grouping: ThreadGrouping, byActivity: Bool = false,
                key: (Row) -> String, computer: (Row) -> String, bot: (Row) -> Bot, botStatus: (Row) -> Bool = { _ in false }) {
        self.grouping = grouping
        let time: (WorkTask) -> Int64 = byActivity ? { $0.endedAt ?? $0.startedAt ?? $0.createdAt } : { $0.createdAt }
        // Stable: rows alike keep the roster's order.
        func newest(_ items: [Item]) -> [Item] {
            items.enumerated().sorted { a, b in
                let times = (time(a.element.task), time(b.element.task))
                if times.0 != times.1 { return times.0 > times.1 }
                return a.offset < b.offset
            }.map(\.element)
        }
        let rows = roster.flatMap { of in
            let shows = botStatus(of)
            return bot(of).work.map { Item(of: of, task: $0, id: "\(key(of))/\($0.id)", shown: $0.statusShown(botStatus: shows)) }
        }
        // A bot-started thread whose status doesn't show isn't under Needs you: its bot's chat carries its card.
        let asks = { (item: Item) in item.task.status == .needsYou && item.shown }
        needsYou = newest(rows.filter(asks))
        var found: [String: Group] = [:]
        var order: [String] = []
        var recent: [Item] = []
        let rest = newest(rows.filter { !asks($0) })
        byStatus = grouping != .status ? [] : StatusGroup.allCases.compactMap { group in
            let rows = rest.filter { $0.statusGroup == group }
            return rows.isEmpty ? nil : (group, rows)
        }
        for row in grouping == .status ? [] : rest {
            guard let group = Self.group(of: row, grouping, key: key, computer: computer, bot: bot) else {
                recent.append(row)
                continue
            }
            if found[group.key] == nil {
                found[group.key] = group
                order.append(group.key)
            }
            found[group.key]?.rows.append(row)
        }
        // A bot's group keeps the bot list's order, a computer's the computers'; the others come as their newest row.
        let keys = switch grouping {
        case .bot: roster.map { Self.botKey(of: $0, key: key, bot: bot) }
        case .computer: roster.map { "computer:\(computer($0))" }
        case .folder, .status, .none: order
        }
        var seen: Set<String> = []
        groups = keys.filter { seen.insert($0).inserted }.compactMap { key in
            found[key].map { group in
                var group = group
                group.rows = group.plans + group.threads
                return group
            }
        }
        self.recent = recent
    }

    /// These rows where `held` has them, each as it is now, and after them the older ones that a further page brought. A
    /// newer one isn't there yet; what is gone is gone.
    public func inPlaces(of held: Self) -> Self {
        let places = Set(held.items.map(\.id))
        guard let newest = held.items.map(\.task.createdAt).max() else { return self }
        let now = Dictionary(items.map { ($0.id, $0) }) { first, _ in first }
        func placed(_ rows: [Item], _ current: [Item]) -> [Item] {
            rows.compactMap { now[$0.id] } + current.filter { !places.contains($0.id) && $0.task.createdAt <= newest }
        }
        var sections = held
        sections.needsYou = placed(held.needsYou, needsYou)
        let shown = Set(held.groups.map(\.key))
        sections.groups = (held.groups + groups.filter { !shown.contains($0.key) }).compactMap { group in
            var group = group
            group.rows = placed(shown.contains(group.key) ? group.rows : [], groups.first { $0.key == group.key }?.rows ?? [])
            return group.rows.isEmpty ? nil : group
        }
        sections.byStatus = StatusGroup.allCases.compactMap { group in
            let rows = placed(held.rows(in: group), rows(in: group))
            return rows.isEmpty ? nil : (group, rows)
        }
        sections.recent = placed(held.recent, recent)
        return sections
    }

    private func rows(in group: StatusGroup) -> [Item] { byStatus.first { $0.group == group }?.rows ?? [] }

    /// The Threads tab's search, the desktop's `threadItems`: the tasks that have a thread whose title or bot's name
    /// (not the box without a bot's) has `query`, newest first, flat.
    public static func found(_ roster: [Row], matching query: String, key: (Row) -> String, bot: (Row) -> Bot,
                             botStatus: (Row) -> Bool = { _ in false }) -> [Item] {
        let rows = roster.flatMap { of in
            let shows = botStatus(of)
            return bot(of).work.filter { $0.thread != nil }.map {
                Item(of: of, task: $0, id: "\(key(of))/\($0.id)", shown: $0.statusShown(botStatus: shows))
            }
        }
        return rows.filter { item in
            let owner = bot(item.of)
            return item.task.title.localizedStandardContains(query) || (!owner.plain && owner.name.localizedStandardContains(query))
        }
        .enumerated().sorted { ($1.element.task.createdAt, $0.offset) < ($0.element.task.createdAt, $1.offset) }.map(\.element)
    }

    /// The Threads tab's dot: the highest of the threads the user started; a bot's never counts.
    public static func dot(in roster: [Row], bot: (Row) -> Bot) -> NotificationDot? {
        roster.flatMap { bot($0).work }.highestDot(\.dot)
    }

    /// The key of a bot's group: every computer's box of threads without a bot shares one, "No bot".
    private static func botKey(of row: Row, key: (Row) -> String, bot: (Row) -> Bot) -> String {
        bot(row).plain ? ThreadGrouping.noBotGroup : "bot:\(key(row))"
    }

    private static func group(of row: Item, _ grouping: ThreadGrouping, key: (Row) -> String, computer: (Row) -> String,
                              bot: (Row) -> Bot) -> Group? {
        let task = row.task, owner = bot(row.of)
        switch grouping {
        case .bot: return Group(key: botKey(of: row.of, key: key, bot: bot), kind: .bot,
                               title: owner.plain ? L10n.tr("No bot") : owner.name)
        case .computer: return Group(key: "computer:\(computer(row.of))", kind: .computer, title: computer(row.of))
        case .status, .none: return nil
        case .folder:
            if task.source?.kind == .routine {
                return Group(key: "routine:\(key(row.of)):\(task.source?.id ?? task.title)", kind: .routine, title: task.title)
            }
            // Every thread in a folder Codync made for it, in one group.
            if task.ownFolder { return Group(key: "folder:own", kind: .folder, title: L10n.tr("Own folder")) }
            // A thread in its own worktree, or in its bot's folder, works where its bot does.
            guard task.worktree == nil, let path = task.wherePath, path != owner.cwd else { return nil }
            return Group(key: "folder:\(path)", kind: .folder, title: path.folderName)
        }
    }
}
