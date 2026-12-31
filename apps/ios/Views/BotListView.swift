import CodyncKit
import CodyncUI
import SwiftUI

/// The bot list: every bot on every computer is a person you can message. What is pinned on any computer stands on top, then the
/// bots of each computer.
/// A `List` with its styling taken away, for the system's reordering: touch and hold opens a bot's
/// menu, and dragging it (before or after the menu shows) moves it among its computer's bots with
/// the same pin state and section (and, with Group by status on, status group); with Group by computer off, among
/// every shown computer's (`MergedRoster`). Dragging a computer's heading moves the computer with its bots; a section's
/// heading folds its bots away and holds its menu.
struct BotListView: View {
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @State private var creating: NewTarget?
    @State private var editing: EditTarget?
    @State private var editingGroup: GroupTarget?
    /// A bot to delete, once confirmed at its row.
    @State private var confirmDelete: BotReference?
    /// The search field is open, and what it finds bots by.
    @State private var searching = false
    @State private var query = ""
    /// A bot whose agent starts over with a fresh context, once confirmed at its row.
    @State private var confirmNewSession: BotReference?
    /// Bumped when a pin changes, so the rows reread this phone's list.
    @State private var pinRevision = 0
    /// What the section name dialog names while it's open.
    @State private var naming: SectionNaming?
    /// The row that's lifted (a `RosterLine` id): a bot to drag or for its menu, or a computer's heading.
    @State private var lifted: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// Computers left out of the list on this device, comma-separated IDs.
    @AppStorage("hiddenComputers") private var hiddenComputers = ""
    /// Computers whose bots are folded away on this device, comma-separated IDs.
    @AppStorage("collapsedComputers") private var collapsedComputers = ""
    /// Sections folded away on this device, by name, one per line: a name never holds a line break.
    // ponytail: one name folds that section on every computer; key it by computer if they must fold apart.
    @AppStorage("collapsedRosterSections") private var collapsedRosterSections = ""

    @AppStorage("rosterSectionOrder") private var sectionOrderData = Data()
    /// Where the Hidden section is unfolded on this device (`HiddenRoster`): folded until then.
    @AppStorage(HiddenRoster.storageKey) private var openHidden = ""
    /// How the computers' bots interleave with Group by computer off, on this device only.
    @AppStorage(MergedRoster.storageKey) private var mergedOrder = ""
    /// The filter menu's layout: a heading per computer, and the bots in no section under a heading per status group.
    @AppStorage(ListLayout.botsByComputer) private var byComputer = true
    @AppStorage(ListLayout.botsByStatus) private var byStatus = false
    @AppStorage(AgentLogos.storageKey) private var agentLogos = true
    @AppStorage(AgentPortrait.storageKey) private var portraitStyle = AgentPortrait.icon
    private var sectionOrder: RosterSectionOrder {
        get { RosterSectionOrder(data: sectionOrderData) }
        nonmutating set { sectionOrderData = newValue.data }
    }

    private var collapsedIDs: Set<ComputerID> { Set(collapsedComputers.split(separator: ",").map(String.init)) }

    private func toggleCollapsed(_ id: ComputerID) {
        var ids = collapsedIDs
        if ids.remove(id) == nil { ids.insert(id) }
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { collapsedComputers = ids.sorted().joined(separator: ",") }
    }

    private var foldedSections: Set<String> {
        get { Set(collapsedRosterSections.split(separator: "\n").map(String.init)) }
        nonmutating set { collapsedRosterSections = newValue.sorted().joined(separator: "\n") }
    }

    private func toggleSection(_ name: String) {
        var names = foldedSections
        if names.remove(name) == nil { names.insert(name) }
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { foldedSections = names }
    }

    /// Renames or removes (nil) a section on `store`'s computer (merged: on every shown computer that
    /// has it); a folded one stays folded under its new name, on this device, at once. A refusal puts
    /// the folds back, unless one was folded or unfolded meanwhile.
    private func renameSection(_ name: String, to newName: String?, on store: BotStore) {
        let scope = scope(store.computer.id)
        let stores = merged ? shownStores.filter { $0.supportsSections && $0.sections.contains(name) } : [store]
        Task {
            // Right before the call, which moves the bots before it waits: one update shows both.
            let orderBefore = sectionOrderData
            var renamedOrder = sectionOrder
            renamedOrder.set(sectionLines(scope).compactMap { $0.sectionName(on: scope) }, on: scope)
            // It keeps its place in the merged list's order and in each renamed computer's, whichever shows.
            for each in [scope, MergedRoster.scope] + stores.map(\.computer.id) { renamedOrder.rename(name, to: newName, on: each) }
            sectionOrder = renamedOrder
            let orderAfter = sectionOrderData
            let before = foldedSections
            let moved = RosterSection.folds(before, renaming: name, to: newName)
            foldedSections = moved
            if await accounts.renameSection(name, to: newName, on: stores) { return }
            if sectionOrderData == orderAfter { sectionOrderData = orderBefore }
            foldedSections = RosterSection.folds(foldedSections, refused: moved, before: before)
        }
    }

    private var shownIDs: Set<ComputerID> {
        Set(ComputerSelection(all: accounts.computers.map(\.id), hidden: hiddenComputers).shown)
    }

    private var shownStores: [BotStore] {
        accounts.computers.filter { shownIDs.contains($0.id) }.compactMap { accounts.store(for: $0.id) }
    }

    /// The shown computers that move a bot with a new message to the top when asked: the computer keeps that
    /// choice, so it reaches every device, unlike the two layout options before it.
    private var ordering: [BotStore] {
        shownStores.filter { $0.connection == .online && $0.hello?.autoOrder != nil }
    }

    private var byActivity: Binding<Bool> {
        Binding(get: { ordering.allSatisfy(\.autoOrder) }, set: { on in
            Analytics.shared.capture(.listLayoutChanged(.bots, option: .activity, on: on))
            withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { for store in ordering { store.setAutoOrder(on) } }
        })
    }

    /// One computer shows a flat list; more get a heading each, unless the list is asked for as one.
    private var grouped: Bool { shownStores.count > 1 && byComputer }

    /// Several computers' bots as one list (Group by computer off): pins on top, same-named sections
    /// together, bots moving across computers, in this device's interleaving.
    private var merged: Bool { shownStores.count > 1 && !byComputer }

    /// What a computer's sections and drags belong to: the computer, or the merged list.
    private func scope(_ computer: ComputerID) -> ComputerID { merged ? MergedRoster.scope : computer }

    /// The shown computers' bots as one list (`merged`), in host order within each computer.
    private var mergedItems: [RosterItem] { accounts.mergedRoster(shownIDs, stored: mergedOrder) }

    /// The bots a drag in `scope` moves among: one computer's, or the merged list's.
    private func scopeItems(_ scope: ComputerID) -> [RosterItem] {
        scope == MergedRoster.scope ? mergedItems : accounts.roster(of: shownIDs).filter { $0.ref.computerId == scope }
    }

    /// Sends each computer its own bots' order and, merged, saves the interleaving here; `animated` unless the
    /// system's reordering already moved the row.
    private func apply(_ items: [RosterItem]?, animated: Bool = true) {
        guard let items else { return }
        // The merged-list bug: a move that springs back (stays at 0 since its fix).
        if merged && !MergedRoster.holds(items) { Analytics.shared.capture(.botDragRefused(grouped: false)) }
        withAnimation(animated ? Motion.reduced(Motion.layout, reduceMotion) : nil) {
            accounts.reorder(items)
            if merged { mergedOrder = MergedRoster.stored(items, over: mergedOrder) }
        }
    }

    /// One place up (-1) or down (+1) among the bots it moves with (VoiceOver).
    private func moveBot(_ item: RosterItem, by offset: Int) {
        apply(MergedRoster.moving(item.ref, by: offset, in: scopeItems(scope(item.ref.computerId)), byStatus: byStatus))
    }

    /// Moves a computer one place up (-1) or down (+1) among the shown ones.
    private func move(_ id: ComputerID, _ offset: Int) {
        let ids = shownStores.map(\.computer.id)
        guard let i = ids.firstIndex(of: id), ids.indices.contains(i + offset) else { return }
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { accounts.move(id, to: ids[i + offset]) }
    }

    /// Computers that can take a new bot right now.
    private var onlineStores: [BotStore] {
        availableStores.filter { $0.connection == .online }
    }

    /// Computers that can take a new bot once they're connected (not ones waiting for an update, or
    /// ones that won't come back: they turned this iPhone away, or are this computer's older identity).
    private var availableStores: [BotStore] {
        accounts.computers.compactMap { accounts.store(for: $0.id) }.filter { $0.mismatch == nil && !accounts.isStale($0.computer.id) }
    }

    /// The roster's rows: what is pinned, then each shown computer's heading (with several computers), in the order they were
    /// dragged into, followed by its bots and sections unless it's folded away; or, merged, every computer's bots as the one
    /// list.
    private var lines: [RosterLine] {
        let query = query.trimmingCharacters(in: .whitespaces)
        if !query.isEmpty {
            // Search: the matching bots of every shown computer, flat, folded ones included.
            if merged {
                return RosterSection.onScreen(mergedItems, order: sectionOrder.saved(on: MergedRoster.scope), matching: query) { $0.bot }
                    .compactMap { item in accounts.store(for: item.ref.computerId).map { RosterLine.bot(item, $0) } }
            }
            return shownStores.flatMap { store in
                accounts.onScreen(store.computer.id, of: shownIDs, order: sectionOrder, matching: query).map { RosterLine.bot($0, store) }
            }
        }
        let pins = pinLines
        if grouped {
            return pins + shownStores.flatMap { store -> [RosterLine] in
                let id = store.computer.id
                return [.computer(id, store)] + (collapsedIDs.contains(id) ? [] : sectionLines(id) + hiddenLines(id, [store]))
            }
        }
        guard let scope = merged ? MergedRoster.scope : shownStores.first?.computer.id else { return pins }
        var rest = sectionLines(scope)
        // With no heading of their own, the bots right under the pinned ones would read as pinned too.
        if !pins.isEmpty, case .bot = rest.first { rest.insert(.label(scope), at: 0) }
        return pins + rest + hiddenLines(scope, shownStores)
    }

    /// The Hidden section of `stores`' bots at the bottom of `scope` (a computer, or the merged list): its heading and,
    /// unfolded, its dimmed rows; nothing while no bot is hidden.
    private func hiddenLines(_ scope: ComputerID, _ stores: [BotStore]) -> [RosterLine] {
        let items = HiddenRoster.items(stores, listed: shownStores, accountId: accounts.accountId)
        guard !items.isEmpty else { return [] }
        let open = HiddenRoster.isOpen(scope, stored: openHidden)
        let heading = RosterLine.hidden(RosterSection(name: L10n.tr("Hidden"), count: items.count, dot: nil, folded: !open), scope)
        guard open else { return [heading] }
        return [heading] + items.compactMap { item in accounts.store(for: item.ref.computerId).map { RosterLine.hiddenBot(item, $0) } }
    }

    private func toggleHidden(_ scope: ComputerID) {
        let stored = HiddenRoster.toggled(scope, stored: openHidden)
        Analytics.shared.capture(.hiddenSectionToggled(open: HiddenRoster.isOpen(scope, stored: stored)))
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { openHidden = stored }
    }

    /// What is pinned on the shown computers, under one label: their workflows, then their bots.
    private var pinLines: [RosterLine] {
        let _ = pinRevision
        let workflows = shownStores.flatMap { store in
            PinnedWorkflows.ids(store.computer.id).filter { id in store.workflows.contains { $0.id == id } }
                .map { RosterLine.workflow($0, store.computer.id, store) }
        }
        let bots = (merged ? mergedItems : accounts.roster(of: shownIDs)).filter(\.bot.pinned)
            .compactMap { item in accounts.store(for: item.ref.computerId).map { RosterLine.bot(item, $0) } }
        return workflows.isEmpty && bots.isEmpty ? [] : [.pinned] + workflows + bots
    }

    /// A computer's bots that aren't pinned, or the merged list's (`MergedRoster.scope`): each section's heading with
    /// its bots (none while folded), then the bots in no section (under the "Bots" label when there are
    /// sections; with Group by status on, under a heading per status group). A merged section's heading speaks for the
    /// first computer that has it.
    private func sectionLines(_ scope: ComputerID) -> [RosterLine] {
        let roster = scopeItems(scope).filter { !$0.bot.pinned }
        let lines = RosterSection.lines(roster, folded: foldedSections, order: sectionOrder.saved(on: scope), byStatus: byStatus) { $0.bot }
        return lines.compactMap { line -> RosterLine? in
            switch line {
            case let .header(section):
                let first = roster.first { $0.bot.section == section.name }
                return first.flatMap { accounts.store(for: $0.ref.computerId) }.map { RosterLine.section(section, scope, $0) }
            case .label: return .label(scope)
            case let .status(group, count): return .status(group, count, scope)
            case let .bot(item): return accounts.store(for: item.ref.computerId).map { RosterLine.bot(item, $0) }
            }
        }
    }

    var body: some View {
        let roster = accounts.roster(of: shownIDs)
        let lines = self.lines
        let movingComputer = lines.contains { $0.id == lifted && $0.computerId != nil }
        let movingSection = lines.first { $0.id == lifted }?.sectionComputer
        List {
            Group {
                ListStart()
                Group {
                    // A newer app release (dismissible; everything still works). Computers update
                    // themselves, so a newer host gets no reminder here.
                    AppUpdateReminder()
                    if !grouped {
                        // One computer: its update notice leads the list.
                        ForEach(shownStores, id: \.computer.id) { updateCard($0) }
                    }
                    // A computer waiting for an update has its card instead; its bots aren't known yet.
                    // Only hidden bots: the Hidden section is the list.
                    if roster.isEmpty && shownStores.allSatisfy({ $0.mismatch == nil && $0.hiddenBots.isEmpty }) {
                        // Computers that turned this iPhone away count as none: the way on is in Computers.
                        EmptyRoster(canCreate: !availableStores.isEmpty, hasComputer: accounts.computers.contains { !accounts.isStale($0.id) },
                                    create: newBot, showComputers: { app.showComputers = true })
                    }
                }
                .padding(.horizontal, Space.s8)
                ForEach(lines) { line in
                    switch line {
                    case .pinned:
                        if movingComputer { Color.clear.frame(height: 0) } else { RosterLabel(title: "Pinned").moveDisabled(true) }
                    case let .computer(_, store): computerHeading(store, roster: roster, folded: movingComputer)
                    case let .section(section, scope, store):
                        if movingComputer { Color.clear.frame(height: 0) } else { sectionHeading(section, scope: scope, store: store) }
                    case .label:
                        if movingComputer { Color.clear.frame(height: 0) } else {
                            RosterLabel(title: "Bots").itemProvider { lift(line) }
                                .accessibilityActions {
                                    Button(L10n.tr("Move up")) { moveSection(line, by: -1) }
                                    Button(L10n.tr("Move down")) { moveSection(line, by: 1) }
                                }
                        }
                    case let .status(group, count, scope):
                        if movingComputer || movingSection == scope { Color.clear.frame(height: 0) } else {
                            RosterStatusLabel(group: group, count: count).moveDisabled(true)
                        }
                    case let .bot(item, store):
                        // A dragged heading folds every computer's bots into their headings. Each
                        // row stays, empty: taking it out would move the lifted heading's place in
                        // the list, and the system then drops the drag.
                        if movingComputer || (movingSection == scope(item.ref.computerId) && !item.bot.pinned) {
                            Color.clear.frame(height: 0)
                        } else {
                            row(item, store: store)
                        }
                    case let .workflow(id, _, store):
                        if movingComputer { Color.clear.frame(height: 0) } else { workflowRow(id, store: store).moveDisabled(true) }
                    case let .hidden(section, scope):
                        if movingComputer { Color.clear.frame(height: 0) } else {
                            RosterSectionHeader(section: section, hasMenu: false, toggle: { toggleHidden(scope) }).moveDisabled(true)
                        }
                    case let .hiddenBot(item, store):
                        if movingComputer || movingSection == scope(item.ref.computerId) {
                            Color.clear.frame(height: 0)
                        } else {
                            hiddenRow(item, store: store).moveDisabled(true)
                        }
                    }
                }
                .onMove(perform: moveLines)
            }
            .listRowInsets(EdgeInsets(top: 0, leading: Space.s8, bottom: 0, trailing: Space.s8))
            .listRowSeparator(.hidden)
            .listRowBackground(Color.clear)
        }
        .listStyle(.plain)
        .returnsToStart(app.toStart)
        // A plain List's top edge is the hard one (an opaque bar over a hairline): soft, like the chat's.
        .scrollEdgeEffectStyle(.soft, for: .top)
        .scrollContentBackground(.hidden)
        .environment(\.defaultMinListRowHeight, 0)
        .background(Palette.background)
        .listTitle(L10n.tr("Bots"), over: .words(accounts.connectionSummary(hidden: hiddenComputers)))
        .toolbar(.visible, for: .navigationBar)
        .toolbar { bar }
        .modifier(ListSearch(searching: $searching, query: $query, prompt: "Search bots"))
        .refreshable {
            for computer in accounts.computers { accounts.store(for: computer.id)?.restartStream() }
            await accounts.refreshCloud()
        }
        .codyncSheet(item: $creating) { target in
            if let store = accounts.store(for: target.computerId) {
                Group {
                    switch target.kind {
                    case .bot:
                        // A new bot can move to another computer until it's created: a new target
                        // (same sheet) keeps the sheet on that computer while it slides away.
                        NewBotView(computers: availableStores.map {
                                       ($0.computer.id, $0.connection == .online ? $0.hostName : "\($0.hostName) (offline)")
                                   },
                                   computer: Binding(get: { target.computerId },
                                                     set: { creating = NewTarget(kind: .bot, computerId: $0) }))
                    case .group:
                        NewGroupView()
                    }
                }
                .environment(store)
            }
        }
        // A new bot or group selects itself; open its chat on the computer it was created on. Watched
        // here, not in the sheet: the dialog closes as it selects, and a closing sheet sees no change.
        .onChange(of: availableStores.map(\.selection)) {
            for store in availableStores {
                guard let botId = store.selection else { continue }
                store.selection = nil
                accounts.selection = BotReference(accountId: accounts.accountId, computerId: store.computer.id, botId: botId)
            }
        }
        .codyncSheet(item: $editing) { target in
            if let store = accounts.store(for: target.computerId) {
                BotEditorView(draft: target.draft).environment(store)
            }
        }
        .codyncSheet(item: $editingGroup) { target in
            if let store = accounts.store(for: target.computerId) {
                GroupSheet(group: target.group).environment(store)
            }
        }
        .sectionNameDialog($naming)
        .onAppear { pinRevision += 1 }
    }

    @ViewBuilder private func workflowRow(_ id: String, store: BotStore) -> some View {
        if let workflow = store.workflows.first(where: { $0.id == id }) {
            Button { app.showWorkflows(on: store.computer.id, workflowId: id) } label: { PinnedWorkflowRow(workflow) }
                .buttonStyle(.plain)
                .contextActions {
                    [MenuItem("Unpin", icon: "pin.slash") {
                        PinnedWorkflows.remove(id, computer: store.computer.id)
                        pinRevision += 1
                    }]
                }
        }
    }

    /// The list's header, as the desktop's: the account; then the computers to show, Search and New.
    @ToolbarContentBuilder private var bar: some ToolbarContent {
        ToolbarItem(placement: .topBarLeading) {
            AccountSwitcherButton()
        }
        ToolbarItemGroup(placement: .topBarTrailing) {
            ComputerFilterHeader(accounts: accounts, hidden: $hiddenComputers, manage: { app.showComputers = true }) {
                ListLayout.option("Group by computer", ListLayout.tracked($byComputer, .bots, .computer, reduceMotion: reduceMotion))
                ListLayout.option("Group by status", ListLayout.tracked($byStatus, .bots, .status, reduceMotion: reduceMotion))
                if !ordering.isEmpty { ListLayout.option("Sort by last active", byActivity) }
            }
            Button(L10n.tr("Search"), systemImage: "magnifyingglass") { searching = true }
            // A native menu: the bar hosts toolbar buttons outside SwiftUI's layout,
            // so an anchored Codync menu can't find where the button is.
            // swiftlint:disable:next bare_menu
            Menu(L10n.tr("New"), systemImage: "plus") {
                Button(L10n.tr("New bot"), systemImage: "plus", action: newBot)
                Button(L10n.tr("New group chat"), systemImage: "person.2", action: newGroup)
                    .disabled(onlineStores.isEmpty)
            }
            // A computer that needs an update can't take a new bot.
            .disabled(availableStores.isEmpty)
        }
    }

    /// A row the system's reordering dropped. A heading moves its computer and its bots (an order
    /// kept on this device); a bot moves only among its computer's bots (merged: every shown
    /// computer's) with the same pin state and section (grouped by status: status group), an order each host syncs to every device (the
    /// merged interleaving stays on this one): dropped among others (another section, another
    /// computer), it goes first or last of its own. Section headings and the Bots label move as groups on this device.
    private func moveLines(from source: IndexSet, to destination: Int) {
        let before = lines
        guard let from = source.first, before.indices.contains(from) else { return }
        var after = before
        after.move(fromOffsets: source, toOffset: destination)
        switch before[from] {
        case let .computer(id, _):
            let old = before.compactMap(\.computerId), new = after.compactMap(\.computerId)
            guard let to = new.firstIndex(of: id), old[to] != id else { return }
            withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { accounts.move(id, to: old[to]) }
        case let .bot(item, _):
            let dropped = MergedRoster.dropping(item.ref, in: after.compactMap(\.botRef), list: scopeItems(scope(item.ref.computerId)),
                                                byStatus: byStatus)
            // The merged-list bug: a drop refused (stays at 0 since its fix). Search shows only some of the bots it moves among.
            if merged && dropped == nil && query.trimmingCharacters(in: .whitespaces).isEmpty {
                Analytics.shared.capture(.botDragRefused(grouped: false))
            }
            // Grouped by status, a bot dropped in another group goes back to its own.
            apply(dropped, animated: merged || byStatus)
        case .pinned, .workflow, .status, .hidden, .hiddenBot:
            break
        case .section, .label:
            guard let computer = before[from].sectionComputer else { return }
            let names = after.compactMap { $0.sectionName(on: computer) }
            withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { sectionOrder.set(names, on: computer) }
        }
    }

    @ViewBuilder private func updateCard(_ store: BotStore) -> some View {
        if let mismatch = store.mismatch {
            UpdateNeededCard(store: store, mismatch: mismatch)
                .padding(.vertical, Space.s8)
                .transition(.opacity)
        }
    }

    /// A light heading per computer, with its update notice. Dragging it moves the computer with its
    /// bots: while it's lifted (`folded`), every computer's bots fold into their headings.
    private func computerHeading(_ store: BotStore, roster: [RosterItem], folded: Bool) -> some View {
        let id = store.computer.id
        let fold = { headingTapped(.fold) { toggleCollapsed(id) } }
        let bots = roster.filter { $0.ref.computerId == id }
        return VStack(spacing: 0) {
            // Not synced while it needs an update: "No bots yet" wouldn't be true; nor over its Hidden section.
            // Its pinned bots stand over it, folded or not.
            ComputerSection(store: store, empty: store.mismatch == nil && bots.isEmpty && store.hiddenBots.isEmpty,
                            collapsed: folded || collapsedIDs.contains(id), dot: bots.filter { !$0.bot.pinned }.highestDot(\.bot.dot),
                            toggle: fold, move: move,
                            reconnect: store.canReconnect ? { headingTapped(.reconnect) { store.restartStream() } } : nil)
                .contentShape(Rectangle())
                .onTapGesture(perform: fold)
            updateCard(store).padding(.horizontal, Space.s8)
        }
        .itemProvider { lift(.computer(id, store)) }
    }

    /// Reports which of a computer's heading's spots took a tap (`computer_heading_tapped`), then does it.
    private func headingTapped(_ target: AnalyticsEvent.ComputerHeadingTarget, _ action: () -> Void) {
        Analytics.shared.capture(.computerHeadingTapped(target))
        action()
    }

    /// A section's heading: tap folds its bots away (on this device); touch and hold to rename or
    /// remove it, its bots staying without one (merged: on every computer that has it). An older
    /// computer has no section menu.
    @ViewBuilder private func sectionHeading(_ section: RosterSection, scope: ComputerID, store: BotStore) -> some View {
        let line = RosterLine.section(section, scope, store)
        let header = RosterSectionHeader(section: section, hasMenu: store.supportsSections, toggle: { toggleSection(section.name) },
                                         moving: lines.first { $0.id == lifted }?.sectionComputer == scope)
            .itemProvider { lift(line) }
            .accessibilityActions {
                Button(L10n.tr("Move up")) { moveSection(line, by: -1) }
                Button(L10n.tr("Move down")) { moveSection(line, by: 1) }
            }
        if store.supportsSections {
            header.contextActions {
                [
                    MenuItem("Rename section…", icon: "pencil") {
                        naming = SectionNaming(title: "Rename section", name: section.name) {
                            renameSection(section.name, to: $0, on: store)
                        }
                    },
                    MenuItem("Remove section", icon: "xmark.circle") { renameSection(section.name, to: nil, on: store) },
                ]
            }
        } else {
            header
        }
    }

    private func moveSection(_ line: RosterLine, by offset: Int) {
        guard let computer = line.sectionComputer, let name = line.sectionName(on: computer) else { return }
        var names = lines.compactMap { $0.sectionName(on: computer) }
        guard let from = names.firstIndex(of: name), names.indices.contains(from + offset) else { return }
        names.swapAt(from, from + offset)
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { sectionOrder.set(names, on: computer) }
    }

    private func row(_ item: RosterItem, store: BotStore) -> some View {
        let bot = item.bot
        let line = RosterLine.bot(item, store)
        let card = RoundedRectangle(cornerRadius: Radius.m, style: .continuous)
        // The agent's logo marks the avatar only while the computer's bots mix agents.
        // Original picture still names the agent when logos are off: that picture is the face.
        let running = bot.isGroup ? nil : bot.runningAgent
        let original = portraitStyle == .original
        let agent = (original || (agentLogos && store.mixesAgents)) ? running : nil
        let name = agent.map { "\(bot.name), \(store.backendName($0))" } ?? bot.name
        // A plain button instead of a NavigationLink: same push, no chevron.
        return Button { accounts.selection = item.ref } label: {
            BotRow(bot: bot, agent: agent)
                .environment(store)
        }
        .buttonStyle(.plain)
        .background(lifted == line.id ? Palette.surface : .clear, in: card)
        .contentShape([.dragPreview, .contextMenuPreview], card)
        .itemProvider { lift(line) }
        .accessibilityLabel(spokenName(name, on: store))
        // The dot, said (Android's `NotificationDot` description).
        .accessibilityValue(bot.dot.map { L10n.tr($0.label) } ?? "")
        .accessibilityActions {
            Button(L10n.tr("Move up")) { moveBot(item, by: -1) }
            Button(L10n.tr("Move down")) { moveBot(item, by: 1) }
        }
        .contextActions {
            var items = [MenuItem(bot.pinned ? "Unpin" : "Pin", icon: bot.pinned ? "pin.slash" : "pin") { store.setPinned(bot, !bot.pinned) }]
            // Below Pin, like the desktop; once the host answers.
            if store.supportsSections { items.append(sectionMenu(bot, store: store)) }
            items += sharedItems(item, store: store)
            if !bot.lead && !bot.isGroup && store.supportsLeadChoice {
                items.append(MenuItem("Make lead agent", icon: "star") { store.setLead(bot) })
            }
            if bot.lead && store.supportsLeadRemoval {
                items.append(MenuItem("Remove as lead agent", icon: "star.slash", detail: L10n.tr("Its routines, like Check in, keep running")) {
                    store.removeLead(bot)
                })
            }
            // The lead stays in sight.
            if !bot.lead {
                items.append(MenuItem("Hide from list", icon: "eye.slash") { store.setHidden(bot, true) })
            }
            // The lead is deleted only once the host answers.
            if !bot.lead || store.supportsLeadChoice {
                items.append(MenuItem("Delete", icon: "trash", destructive: true) { confirmDelete = item.ref })
            }
            return items
        }
        .modifier(RowQuestions(item: item, store: store, deleting: $confirmDelete, restarting: $confirmNewSession))
    }

    /// What VoiceOver calls a row: its bot, and with several computers which one it's on.
    private func spokenName(_ name: String, on store: BotStore) -> String {
        guard accounts.computers.count > 1 else { return name }
        return L10n.fill(L10n.tr("{bot} on {computer}"), ["bot": name, "computer": store.hostName])
    }

    /// A hidden bot's row: dimmed, opens its chat like any; touch and hold shows it in the list again. It doesn't move.
    private func hiddenRow(_ item: RosterItem, store: BotStore) -> some View {
        let bot = item.bot
        return Button { accounts.selection = item.ref } label: {
            BotRow(bot: bot, agent: nil)
                .environment(store)
                .opacity(0.5)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(spokenName(bot.name, on: store))
        .contextActions {
            // Never the lead (it can't be hidden), so Delete is always offered.
            [
                MenuItem("Unhide", icon: "eye") {
                    Analytics.shared.capture(.botUnhidden(.list))
                    withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { store.setHidden(bot, false) }
                },
            ] + sharedItems(item, store: store) + [
                MenuItem("Delete", icon: "trash", destructive: true) { confirmDelete = item.ref },
            ]
        }
        .modifier(RowQuestions(item: item, store: store, deleting: $confirmDelete, restarting: $confirmNewSession))
    }

    /// Edit profile (Edit group), Mark as read and New session: in every row's menu, hidden or not.
    private func sharedItems(_ item: RosterItem, store: BotStore) -> [MenuItem] {
        let bot = item.bot
        var items = [
            bot.isGroup
                ? MenuItem(bot.ownedBy == nil ? "Edit group" : "Group chat", icon: "person.2") { editingGroup = GroupTarget(computerId: item.ref.computerId, group: bot) }
                : MenuItem("Edit profile", icon: "pencil") { editing = EditTarget(computerId: item.ref.computerId, draft: BotDraft(bot)) },
            MenuItem("Mark as read", icon: "checkmark.message") { store.markAllRead(bot.id) },
        ]
        // A group has no agent session of its own.
        if !bot.isGroup {
            items.append(MenuItem("New session", icon: "arrow.counterclockwise") { confirmNewSession = item.ref })
        }
        return items
    }

    /// "Move to section ▸": the computer's other sections (merged: every shown computer's, as a section
    /// shows once for all of them; by the names the user gave them, never translated), a new one, and
    /// out of its own.
    private func sectionMenu(_ bot: Bot, store: BotStore) -> MenuItem {
        let names = merged ? RosterSection.sorted(Set(shownStores.flatMap(\.sections))) : store.sections
        var rows = names.filter { $0 != bot.section }.map { name in
            MenuItem(name, icon: "tray", verbatim: true) { store.setSection(bot, to: name) }
        }
        rows.append(MenuItem("New section…", icon: "plus", divider: !rows.isEmpty) {
            naming = SectionNaming(title: "New section", name: "") { store.setSection(bot, to: $0) }
        })
        if bot.section != nil {
            rows.append(MenuItem("Remove from section", icon: "minus.circle") { store.setSection(bot, to: nil) })
        }
        return MenuItem("Move to section", icon: "tray", submenu: rows)
    }

    /// The system asks for a row's item as it lifts; the row shows as lifted until it lets go.
    /// A heading folds the bots away and back with an animation.
    private func lift(_ line: RosterLine) -> NSItemProvider {
        let id = line.id
        let animation = (line.computerId != nil || line.sectionComputer != nil) ? Motion.reduced(Motion.layout, reduceMotion) : nil
        withAnimation(animation) { lifted = id }
        return LiftItem { Task { @MainActor in if lifted == id { withAnimation(animation) { lifted = nil } } } }
    }

    /// A group chat is made on one computer (the first one online), which has it.
    private func newGroup() {
        guard let store = onlineStores.first else { return }
        Task {
            // Let the menu fold away before the dialog slides up.
            try? await Task.sleep(for: .milliseconds(200))
            creating = NewTarget(kind: .group, computerId: store.computer.id)
        }
    }

    /// A new bot starts on the first computer online; the dialog's Computer row can move it.
    private func newBot() {
        guard let store = onlineStores.first ?? availableStores.first else { return }
        creating = NewTarget(kind: .bot, computerId: store.computer.id)
    }
}

/// What a bot's row asks before the bot is deleted or its agent starts over. The system points its card at the view that
/// asks: at the row, not at the list.
private struct RowQuestions: ViewModifier {
    let item: RosterItem
    let store: BotStore
    @Binding var deleting: BotReference?
    @Binding var restarting: BotReference?

    func body(content: Content) -> some View {
        content
            .deleteBotConfirmation(Binding(get: { deleting == item.ref ? item.bot : nil }, set: { if $0 == nil { deleting = nil } }))
            .confirmation("Start a new session?",
                          isPresented: Binding(get: { restarting == item.ref }, set: { if !$0 { restarting = nil } }),
                          message: "The conversation stays here, but the agent starts with a fresh context.") {
                [DialogAction("New session") { store.newSession(item.bot.id) }]
            }
            .environment(store)
    }
}
