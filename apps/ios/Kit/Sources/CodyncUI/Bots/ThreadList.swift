import CodyncKit
import SwiftUI

/// The drawer's list of threads, the desktop's: what needs the user, then the groups the list's options make (folders and
/// routines, bots or computers, a heading that folds it on this device, its plan threads last under a small Plans
/// label; or status groups, a heading with a count over each), then the rest, newest first, the last of
/// it on demand. A row is a thread's title (a routine's run: when it started) and one mark at its end for how it
/// stands; the one the page beside the list shows has a ground. A row with a thread opens it there; one without, its bot's
/// chat at its card when it needs the user, else the bot's details. The row's mark is `ThreadMark`: for a thread the user
/// started it is its notification dot while unseen, for one a bot started nothing unless its computer shows bot threads'
/// status; a folded heading shows `Group.folded`. The box of threads without
/// a bot has no chat or details:
/// its row without a thread opens nothing (the desktop's). Touch and hold: the thread's menu
/// (the desktop's `threadMenuItems`). While searching, `found` replaces the sections: one flat list of those rows.
public struct ThreadList: View {
    let sections: ThreadSections<RosterItem>
    let found: [ThreadSections<RosterItem>.Item]?
    let store: (RosterItem) -> BotStore?
    /// The bot's details, on a page.
    let openDetails: (RosterItem, DetailsTab) -> Void
    /// The bot's chat, at the card `task` waits on when it needs the user.
    let openChat: (RosterItem, WorkTask) -> Void
    /// The list reached its end: older threads load from there.
    let loadMore: (() -> Void)?
    /// Group headings folded on this device, by key, one per line.
    @AppStorage("foldedThreadSections") private var foldedKeys = ""
    @State private var showsAll = false
    @State private var question: WorkQuestion?
    /// The thread whose new name the rename sheet asks for, from its row's menu.
    @State private var renaming: ThreadRename?
    /// The thread the page beside the list shows.
    let shown: ThreadReference?
    let open: (ThreadTarget) -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.openURL) private var openURL

    private static let shownRecent = 8
    private static let face: CGFloat = 18
    /// A group's rows start under its name.
    private static let indent = face + Space.s8
    private static let card = RoundedRectangle(cornerRadius: Radius.m, style: .continuous)

    public init(sections: ThreadSections<RosterItem>, found: [ThreadSections<RosterItem>.Item]? = nil, shown: ThreadReference?,
                store: @escaping (RosterItem) -> BotStore?, open: @escaping (ThreadTarget) -> Void,
                openDetails: @escaping (RosterItem, DetailsTab) -> Void, openChat: @escaping (RosterItem, WorkTask) -> Void,
                loadMore: (() -> Void)? = nil) {
        self.loadMore = loadMore
        self.sections = sections
        self.shown = shown
        self.open = open
        self.found = found
        self.store = store
        self.openDetails = openDetails
        self.openChat = openChat
    }

    private var folded: Set<String> { Set(foldedKeys.split(separator: "\n").map(String.init)) }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                if let found {
                    rows(found, in: "found")
                } else {
                    sectionRows
                }
            }
            .padding(.horizontal, Space.s8)
            .padding(.bottom, Space.s24)
        }
        .background(Palette.background)
        // The bot list's top edge: the rows fade softly under the bar.
        .scrollEdgeEffectStyle(.soft, for: .top)
        .workQuestion($question)
        .threadRename($renaming)
    }

    /// What needs the user, the groups, then the rest.
    @ViewBuilder private var sectionRows: some View {
        let recent = showsAll ? sections.recent : Array(sections.recent.prefix(Self.shownRecent))
        let byStatus = sections.grouping == .status
        if !sections.needsYou.isEmpty {
            label("Needs you", count: byStatus ? sections.needsYou.count : nil)
            rows(sections.needsYou, in: "needs")
        }
        // Grouped by status: each group below Needs you, flat, under its heading and count.
        ForEach(sections.byStatus, id: \.group) { part in
            label(part.group.title(bots: false), count: part.rows.count)
            rows(part.rows, in: "group/status:\(part.group.rawValue)")
        }
        ForEach(ThreadSections<RosterItem>.Group.Kind.allCases, id: \.self) { kind in
            let groups = sections.groups.filter { $0.kind == kind }
            if !groups.isEmpty {
                label(title(kind))
                ForEach(groups, id: \.key) { group($0) }
            }
        }
        if !sections.recent.isEmpty {
            label("Recent")
            rows(recent, in: "recent")
            if recent.count < sections.recent.count {
                Button { withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { showsAll = true } } label: {
                    Text(L10n.tr("Show more")).foregroundStyle(Palette.tertiary).rowFrame()
                }
                .buttonStyle(.plain)
            }
        }
        // Not while Recent hides rows behind Show more. A new id each time rows come, so an end still in view asks
        // again. ponytail: rows landing in folded groups keep the end in view and page on; fine at 30 a page.
        if let loadMore, recent.count == sections.recent.count {
            Color.clear.frame(height: 1).onAppear(perform: loadMore).id(rowCount)
        }
    }

    private var rowCount: Int {
        sections.needsYou.count + sections.groups.reduce(0) { $0 + $1.rows.count } + sections.byStatus.reduce(0) { $0 + $1.rows.count }
            + sections.recent.count
    }

    private func title(_ kind: ThreadSections<RosterItem>.Group.Kind) -> String {
        switch kind {
        case .folder: "Folders"
        case .routine: "Routines"
        case .bot: "Bots"
        case .computer: "Computers"
        }
    }

    /// A part's heading; `count`, how many rows it has (grouped by status).
    private func label(_ title: String, count: Int? = nil) -> some View {
        HStack(spacing: Space.s6) {
            Text(L10n.tr(title))
                .font(.footnote.weight(.semibold))
            if let count { Text("\(count)").font(.footnote) }
        }
        .foregroundStyle(Palette.secondary)
        .padding(.horizontal, Space.s12)
        .padding(.top, Space.s12)
        .padding(.bottom, Space.s6)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }

    @ViewBuilder private func group(_ group: ThreadSections<RosterItem>.Group) -> some View {
        let isFolded = folded.contains(group.key)
        let of = group.rows[0].of
        let plain = group.key == ThreadGrouping.noBotGroup
        // Folded, its heading still says what is new in it, else the highest status its rows show.
        let heading = isFolded ? group.folded : nil
        let mark = heading?.mark
        Button { toggle(group.key) } label: {
            HStack(spacing: Space.s8) {
                switch group.kind {
                case .bot where !plain: BotAvatar(bot: of.bot, size: Self.face, animated: false)
                case .bot: NoBotAvatar(size: Self.face)
                case .folder: Image(systemName: "folder").foregroundStyle(Palette.secondary)
                case .routine: Image(systemName: "clock").foregroundStyle(Palette.secondary)
                case .computer: Image(systemName: "desktopcomputer").foregroundStyle(Palette.secondary)
                }
                Text(group.title)
                    .font(.body.weight(.semibold))
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
                Spacer(minLength: Space.s8)
                if let mark { ThreadMarkView(mark: mark) }
                Image(systemName: "chevron.down")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(Palette.tertiary)
                    .rotationEffect(.degrees(isFolded ? -90 : 0))
            }
            .rowFrame()
        }
        .buttonStyle(.plain)
        .accessibilityValue(L10n.tr(isFolded ? "Collapsed" : "Expanded"))
        .accessibilityIdentifier(mark.map { "heading-\($0.accessibilityID)" } ?? "heading")
        .onChange(of: mark, initial: true) { if let heading { HeadingMarkReport.report(heading.mark, from: heading.from, store: store) } }
        if !isFolded {
            // A routine's runs are told apart by when they started.
            let named = { (item: ThreadSections<RosterItem>.Item) in
                group.kind == .routine ? RelativeTime.separator(Date(milliseconds: item.task.createdAt)) : item.task.title
            }
            // Its plans first, apart above its other threads under a small Plans heading.
            let plans = group.plans
            if !plans.isEmpty {
                let plansFolded = folded.contains(group.plansKey)
                Button { toggle(group.plansKey) } label: {
                    HStack(spacing: Space.s4) {
                        Text(L10n.tr("Plans")).font(.footnote)
                        // Folded, it still says what is new in its plans, as a folded group's heading does.
                        if plansFolded, let mark = group.foldedPlans?.mark { ThreadMarkView(mark: mark) }
                        Image(systemName: "chevron.down")
                            .font(.caption2.weight(.semibold))
                            .rotationEffect(.degrees(plansFolded ? -90 : 0))
                    }
                    .foregroundStyle(Palette.tertiary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.leading, Self.indent)
                    .padding(.horizontal, Space.s12)
                    .padding(.vertical, Space.s2)
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(.isHeader)
                .accessibilityValue(L10n.tr(plansFolded ? "Collapsed" : "Expanded"))
                if !plansFolded { rows(plans, in: "group/\(group.key)/plans", indent: Self.indent, planMark: false, label: named) }
                // A small gap sets its other threads apart below.
                if !group.threads.isEmpty { Color.clear.frame(height: 8) }
            }
            rows(group.threads, in: "group/\(group.key)", indent: Self.indent, label: named)
        }
    }

    /// One part's rows (`part`: Needs you, a group, Recent, the search's), with ids of that part's own: the same thread
    /// in two parts, or moving between them as it changes, is never a row the lazy stack reuses with the other part's
    /// layout (a group's row drawn without its indent).
    /// `planMark`: a plan says so on its row, except under a group's Plans heading.
    private func rows(_ items: [ThreadSections<RosterItem>.Item], in part: String, indent: CGFloat = 0, planMark: Bool = true,
                      label: ((ThreadSections<RosterItem>.Item) -> String)? = nil) -> some View {
        ForEach(items.map { (id: "\(part)/\($0.id)", item: $0) }, id: \.id) { entry in
            row(entry.item, label: label?(entry.item), indent: indent, planMark: planMark && entry.item.task.isPlan)
        }
    }

    /// A thread's row: a tap opens it, and its pull request's mark (a button of its own) opens the pull request. Its title
    /// is heavier where the page shows it and where something waits for the reader.
    private func row(_ item: ThreadSections<RosterItem>.Item, label: String?, indent: CGFloat, planMark: Bool) -> some View {
        let isShown = shown == ThreadTarget(of: item.of, task: item.task).reference
        return HStack(spacing: Space.s8) {
            // The coding agent it runs on; its place kept without one, so titles line up.
            Group {
                if let agent = item.task.agent(of: item.of.bot) {
                    AgentIcon(registry: store(item.of)?.agentRegistry(agent) ?? agent, size: 16)
                } else {
                    Color.clear
                }
            }
            .frame(width: 16, height: 16)
            if planMark {
                Image(systemName: "list.bullet.clipboard")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(Palette.secondary)
                    .accessibilityLabel(L10n.tr("Plan"))
            }
            Text(label ?? item.task.title)
                .font(.body.weight(isShown || item.task.dot != nil ? .semibold : .regular))
                .foregroundStyle(Palette.text)
                .lineLimit(1)
            // Its thread runs on a fallback.
            if item.task.fallback != nil {
                Image(systemName: "arrow.turn.down.right")
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(Palette.tertiary)
                    .transition(.opacity)
                    .accessibilityLabel(L10n.tr("On a fallback"))
            }
            Spacer(minLength: Space.s8)
            if let pr = item.task.pr { PullRowMark(pr: pr) }
            if let mark = item.mark { ThreadMarkView(mark: mark) }
        }
        .padding(.leading, indent)
        .rowFrame()
        .background(isShown ? Palette.fieldStrong : .clear, in: Self.card)
        .contentShape(.contextMenuPreview, Self.card)
        .onTapGesture { choose(item) }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isShown ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { choose(item) }
        // The row is one element, so UI tests find its mark by the row.
        .accessibilityIdentifier(item.mark?.accessibilityID ?? "thread-row")
        .contextActions { menu(item) }
    }

    private func choose(_ item: ThreadSections<RosterItem>.Item) {
        if item.task.thread != nil {
            open(ThreadTarget(of: item.of, task: item.task))
        } else if item.of.bot.plain {
            return
        } else if item.task.status == .needsYou {
            openChat(item.of, item.task)
        } else {
            openDetails(item.of, .details)
        }
    }

    /// Its thread, its pull request, its bot's chat, what its bot's box does with it, what can be copied, and Drop last
    /// (`ThreadMenu`).
    private func menu(_ item: ThreadSections<RosterItem>.Item) -> [MenuItem] {
        let (task, bot) = (item.task, item.of.bot)
        guard let store = store(item.of) else { return [] }
        return ThreadMenu(
            task: task, bot: bot, home: store.hello?.home ?? "", enabled: !store.isOffline,
            routineRunsTalk: store.routineRunsTalk,
            openThread: task.thread == nil ? nil : { open(ThreadTarget(of: item.of, task: task)) },
            openChat: { openChat(item.of, task) },
            rename: store.renamesThreads ? { renaming = ThreadRename(store: store, botId: bot.id, task: task) } : nil,
            openPull: { openURL.open($0.url, as: .pullRequest) },
            act: { action in
                store.run(action, on: task, of: bot, ask: { question = $0 }, settings: { openDetails(item.of, .settings) })
            },
            switchBack: store.switchBack(of: task, botId: bot.id)
        ).items
    }

    private func toggle(_ key: String) {
        var keys = folded
        if keys.remove(key) == nil { keys.insert(key) }
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { foldedKeys = keys.sorted().joined(separator: "\n") }
    }
}

private extension View {
    /// A row's height and tap area, full width.
    func rowFrame() -> some View {
        padding(.horizontal, Space.s12).frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
    }
}

/// `threads_heading_mark`, once per app session: a folded heading shows coral, from the thread `from`.
@MainActor private enum HeadingMarkReport {
    static var reported = false

    static func report(_ mark: ThreadMark, from: ThreadSections<RosterItem>.Item, store: (RosterItem) -> BotStore?) {
        // Counted only once its computer's hello says whether bot threads' status shows.
        guard !reported, mark == .status(.failed) || mark == .dot(.failed), let store = store(from.of), store.hello != nil else { return }
        reported = true
        Analytics.shared.capture(.threadsHeadingMark(from.task.origin ?? .bot, botStatus: store.showsBotThreadStatus))
    }
}
