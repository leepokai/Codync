import CodyncKit
import CodyncUI
import SwiftUI

struct RootView: View {
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @Environment(AccountSession.self) private var account
    @AppStorage("onboardingCompleted") private var onboardingCompleted = false
    /// Chose to go on without signing in (docs/architecture/connections/sign-in-and-pairing.md); signing in or starting
    /// over ends it.
    @AppStorage("withoutAccount") private var withoutAccount = false
    /// The bot list's computers left out, its section order and layout, which the Threads tab follows.
    @AppStorage("hiddenComputers") private var hiddenComputers = ""
    @AppStorage("rosterSectionOrder") private var sectionOrderData = Data()
    @AppStorage(ListLayout.botsByComputer) private var botsByComputer = true
    @AppStorage(MergedRoster.storageKey) private var mergedOrder = ""
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var width
    /// First launch only: past the welcome, on to setup.
    @State private var welcomed = false
    /// In the pairing flow by choice: a computer turning up in the account doesn't pull it back to the choice.
    @State private var pairingNew = false
    /// The account computer the choice page is asking for access.
    @State private var asking: CloudComputer?
    /// New cloud computer, opened from the first-run pages.
    @State private var startsCloud = false
    /// A cloud computer was made there: setup waits for it (`CloudStartView`) until it's reached.
    @State private var startedCloud = false
    /// Cloud computers the wait was left with Back: setup doesn't wait for them again.
    @State private var passedCloud: Set<String> = []

    var body: some View {
        Group {
            if mustSignIn {
                // Computers paired signed out wait in the signed-out context.
                WelcomeView(signedOutComputers: accounts.computers.count) {
                    Analytics.shared.capture(.continuedWithoutAccount)
                    animateSetup { withoutAccount = true }
                }
                .transition(.opacity)
            } else if !onboardingCompleted && accounts.computers.isEmpty {
                setup
            } else {
                tabs
            }
        }
        .background(Palette.background)
        .reviewInvitation()
        .onChange(of: account.isSignedIn) { _, signedIn in
            if signedIn { withoutAccount = false }
        }
        // A cloud computer made here belongs to that account: another one's newest isn't waited for.
        .onChange(of: accounts.accountId) { startedCloud = false }
        .onChange(of: accounts.computers.isEmpty, initial: true) { _, empty in
            // Reaching a computer (paired, or approved through the account) or explicitly skipping completes
            // setup. Keep this device-level milestone across account changes and unpairing.
            if !empty { completeOnboarding(via: startedCloud ? .cloud : accounts.approvedAccess.isEmpty ? .paired : .account) }
        }
        .notice("Something went wrong", isPresented: errorShown, message: errorMessage)
        .notice(pairingLinkTitle, isPresented: pairingLinkShown, message: pairingLinkMessage, onCancel: { app.answerPairingLink(.cancel) }) {
            [DialogAction("Pair") { app.answerPairingLink(.pair) }]
        }
        .codyncOverlay(isPresented: Binding(get: { screenTarget.wrappedValue != nil }, set: { if !$0 { screenTarget.wrappedValue = nil } })) { close in
            if let target = screenTarget.wrappedValue, let store = accounts.store(for: target.computerId) {
                ScreenView(watching: target.request.watching, close: close)
                    .environment(store)
                    .id(target.id)
            }
        }
        .codyncSheet(isPresented: Bindable(app).showComputers) { ComputersView() }
        // Here, not on the setup pages: the wait for the new computer replaces them as the sheet closes.
        .codyncSheet(isPresented: $startsCloud) {
            if let store = accounts.cloudMachine { NewCloudComputerSheet(store: store) { animateSetup { startedCloud = true } } }
        }
        // Here, not on the choice page: approval replaces that page while this sheet says so.
        .codyncSheet(item: $asking) { computer in
            AccessRequestView(computer: computer, pending: accounts.pendingAccess[computer.computerId])
        }
        .codyncSheet(isPresented: Bindable(app).showUsage) { UsageSheet() }
    }

    /// First run, until a computer is reached or setup is skipped.
    private var setup: some View {
        setupPage
            // Whether Codync Cloud is open to this account, and a cloud computer still preparing from before.
            .task(id: account.isSignedIn ? accounts.accountId : nil) { if account.isSignedIn { await accounts.cloudMachine?.refresh() } }
    }

    @ViewBuilder
    private var setupPage: some View {
        if !welcomed && !account.isSignedIn && !withoutAccount {
            WelcomeView { animateSetup { welcomed = true } }
                .transition(.move(edge: .leading).combined(with: .opacity))
        } else if account.isSignedIn && !accounts.cloudListLoaded {
            // Whether the account has computers decides the first page: none flashes by before that's known.
            Spinner(size: 28)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .transition(.opacity)
        } else if let machine = cloudStart {
            // In the account, not on this iPhone yet: a lookup or request the network lost is asked again while it waits.
            let reaching = machine.start == .connecting ? machine.computerId : nil
            CloudStartView(machine: machine, back: {
                animateSetup {
                    startedCloud = false
                    passedCloud.insert(machine.id)
                }
            }, skip: { completeOnboarding(via: .skipped) }) {
                AccountSwitcherButton()
            }
            .task(id: reaching) { if let reaching { await accounts.reachCloudComputer(reaching) } }
            .transition(.opacity)
        } else if !pairingNew && !askableComputers.isEmpty {
            ChooseComputerView(computers: askableComputers, ask: { asking = $0 },
                               pairNew: { animateSetup { pairingNew = true } }, skip: { completeOnboarding(via: .skipped) },
                               startCloud: startCloud) {
                AccountSwitcherButton()
            }
            .transition(.move(edge: .leading).combined(with: .opacity))
        } else {
            PairingView(onSkip: { completeOnboarding(via: .skipped) }, onContinue: { pairingNew = true }, startCloud: startCloud) {
                if !askableComputers.isEmpty {
                    BackButton { animateSetup { pairingNew = false } }
                } else if account.isSignedIn {
                    AccountSwitcherButton()
                } else {
                    BackButton {
                        animateSetup {
                            welcomed = false
                            withoutAccount = false
                        }
                    }
                }
            }
            .transition(.move(edge: .trailing).combined(with: .opacity))
        }
    }

    /// The system's tabs, each kept alive (scroll position, open chat), under the app's own row of them, and the bot list or
    /// the thread list in the drawer at their left. In a window as wide as an iPad's the system's bar along the top stands in
    /// the row's place.
    private var tabs: some View {
        let threads = accounts.threadRoster(hidden: hiddenComputers, sectionOrder: RosterSectionOrder(data: sectionOrderData),
                                            merged: botsByComputer ? nil : mergedOrder)
        let shown = Set(ComputerSelection(all: accounts.computers.map(\.id), hidden: hiddenComputers).shown)
        let bots = accounts.roster(of: shown)
        // What the button that opens the bot list says for the bots the Bots tab doesn't show.
        let others = bots.filter { $0.ref != accounts.selection }.highestDot(\.bot.dot)
        let dots = self.dots(bots: bots, threads: threads)
        let starts = accounts.canStartThread(in: threads, hidden: hiddenComputers)
        let bar: Visibility = width == .regular && !tabRowGivesWay ? .visible : .hidden
        let listed = app.drawer.isOpen ? app.drawer.list : nil
        return DrawerStage(app.drawer) {
            BotListView().tracked(listed == .bots ? .screenViewed(.bots) : nil)
        } threads: {
            ThreadListView(roster: threads).tracked(listed == .threads ? .screenViewed(.allWork) : nil)
        } page: {
            TabView(selection: Binding(get: { app.tab }, set: { choose($0, starts: starts) })) {
                Tab(L10n.tr(AppTab.bots.title), image: "bot", value: AppTab.bots) {
                    BotsTab(others: others, shown: shown).toolbar(bar, for: .tabBar).environment(\.standsBehind, app.tab != .bots)
                }
                .tabDot(dots[.bots])
                Tab(L10n.tr(AppTab.threads.title), systemImage: "checklist", value: AppTab.threads) {
                    ThreadsTab(roster: threads).toolbar(bar, for: .tabBar).environment(\.standsBehind, app.tab != .threads)
                }
                .tabDot(dots[.threads])
                Tab(L10n.tr(AppTab.more.title), systemImage: "circle.grid.2x2", value: AppTab.more) {
                    ExtensionsTab(others: others).toolbar(bar, for: .tabBar).environment(\.standsBehind, app.tab != .more)
                }
                .tabDot(dots[.more])
            }
            .tint(Palette.text)
            .tabDots([0: dots[.bots], 1: dots[.threads], 2: dots[.more]])
            .withTabRow(away: tabRowGivesWay, dots: dots) { choose($0, starts: starts) }
            .environment(\.openBot) { app.show($0) }
        }
        .tracked(app.tab == .more ? .screenViewed(.more) : nil)
        .createsBots()
        // Never the other list while one is on the screen.
        .onChange(of: app.drawer.isShown ? nil : app.tab, initial: true) { _, tab in
            if let tab { app.drawer.list = tab == .threads ? .threads : .bots }
        }
        .onChange(of: app.tab) { left, _ in if left == .threads { accounts.leaveThreads() } }
        // Without a chat to show, or once its bot is gone, the Bots tab goes on with the list's first one.
        .onChange(of: accounts.selectionIsGone ? accounts.firstBot(of: shown, merged: botsByComputer ? nil : mergedOrder) : nil, initial: true) { _, first in
            if let first { accounts.selection = first }
        }
        // Over the tabs once the launch splash is gone, never over welcome or setup.
        .codyncSheet(isPresented: Binding(get: { app.whatsNew.isPresented && !app.launching },
                                          set: { app.whatsNew.isPresented = $0 })) {
            WhatsNewSheet(announcements: app.whatsNew.due)
                .onAppear { app.whatsNew.shown() }
        }
    }

    /// The tabs' dots, no counts: what waits on a tab behind the one in front. On the More tab the button that opens
    /// the bot list speaks for the bots it lists, and the Bots tab for the one it shows.
    private func dots(bots: [RosterItem], threads: [RosterItem]) -> [AppTab: NotificationDot] {
        var dots: [AppTab: NotificationDot] = [:]
        switch app.tab {
        case .bots: break
        case .threads: dots[.bots] = bots.highestDot(\.bot.dot)
        case .more: dots[.bots] = bots.first { $0.ref == accounts.selection }?.bot.dot
        }
        if app.tab != .threads { dots[.threads] = ThreadSections.dot(in: threads) { $0.bot } }
        // A workflow's run waits for an approval, on any computer.
        if app.tab != .more, accounts.computers.contains(where: { accounts.store(for: $0.id)?.runWaits == true }) {
            dots[.more] = .needsYou
        }
        return dots
    }

    /// Under a page opened from a chat or a thread, whose own way back is at the top.
    private var tabRowGivesWay: Bool {
        switch app.tab {
        case .bots: app.chatCovered
        case .threads: app.threadCovered
        case .more: false
        }
    }

    /// A tap on the tab in front: the chat's newest message, a new thread where one can start (`starts`), or the cards, from
    /// their start once they show.
    private func choose(_ tab: AppTab, starts: Bool) {
        guard tab == app.tab else { return app.tab = tab }
        switch tab {
        case .threads: if starts { app.startThread(by: .tab) }
        case .more where !app.extensions.isEmpty: app.extensions = []
        case .bots, .more: app.toStart[tab, default: 0] += 1
        }
    }

    /// Signed out, a build with accounts offers signing in or going on without one. While Clerk restores, the last
    /// signed-in account's context stays on screen, so an offline launch still reaches its computers.
    private var mustSignIn: Bool {
        account.isConfigured && !account.isSignedIn && !withoutAccount && (account.isReady || accounts.accountId == nil)
    }

    /// The cloud computer setup waits for: one still preparing (made here, or on another device) and not left with Back,
    /// or the one made here.
    private var cloudStart: CloudMachine? {
        account.isSignedIn ? accounts.cloudMachine?.starting(started: startedCloud, passed: passedCloud) : nil
    }

    /// Opens New cloud computer from the setup pages, while Codync Cloud is open to the account.
    private var startCloud: (() -> Void)? {
        account.isSignedIn && accounts.cloudMachine?.available == true ? { startsCloud = true } : nil
    }

    /// What the choice page offers: an older copy of a computer doesn't count as one more.
    private var askableComputers: [CloudComputer] {
        accounts.cloudComputers.filter { !accounts.isOlderCopy($0) }
    }

    private func animateSetup(_ change: () -> Void) {
        withAnimation(Motion.reduced(Motion.layout, reduceMotion), change)
    }

    /// Once per setup (Start over begins a new one): the first computer reached, or Skip.
    private func completeOnboarding(via: AnalyticsEvent.OnboardingVia) {
        guard !onboardingCompleted else { return }
        onboardingCompleted = true
        Analytics.shared.capture(.onboardingCompleted(via: via))
    }

    // MARK: one place for every computer's errors and screen requests

    private var errorMessage: String? {
        accounts.lastError ?? accounts.computers.lazy.compactMap { accounts.store(for: $0.id)?.lastError }.first
    }

    private var errorShown: Binding<Bool> {
        Binding(get: { errorMessage != nil }, set: { shown in
            guard !shown else { return }
            accounts.lastError = nil
            for computer in accounts.computers { accounts.store(for: computer.id)?.lastError = nil }
        })
    }

    // MARK: a pairing link opened from outside the app

    /// Only the answer ends it: the system clears `isPresented` before it runs the button that was tapped.
    private var pairingLinkShown: Binding<Bool> { Binding(get: { accounts.pairingLink != nil }, set: { _ in }) }

    private var pairingLinkTitle: String {
        L10n.fill(L10n.tr("Pair with {name}?"), ["name": accounts.pairingLink?.shownName ?? ""])
    }

    private var pairingLinkMessage: String? {
        accounts.pairingLink.map { L10n.fill(L10n.tr("A link or code opened outside this app asks to pair this phone with that computer ({address}). Pair only if it comes from your own computer."), ["address": $0.places]) }
    }

    private struct ScreenTarget: Identifiable {
        let computerId: ComputerID
        let request: ScreenRequest
        var id: String { "\(computerId)/\(request.id)" }
    }

    /// Any computer's "open the screen" request (chat toolbar, computers list, `codync://screen`).
    private var screenTarget: Binding<ScreenTarget?> {
        Binding(get: {
            accounts.computers.lazy.compactMap { c in
                accounts.store(for: c.id)?.screenRequest.map { ScreenTarget(computerId: c.id, request: $0) }
            }.first
        }, set: { target in
            guard target == nil else { return }
            for computer in accounts.computers { accounts.store(for: computer.id)?.screenRequest = nil }
        })
    }
}

/// Where your bots show up outside the app: Widget, Live Activity and Dynamic Island,
/// each designed and switched on here. A sheet over Settings.
struct StateSheet: View {
    enum Surface: Hashable { case widget, liveActivity, island }

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var surface = Surface.widget

    var body: some View {
        VStack(spacing: 0) {
            SegmentedChoice(selection: $surface, options: [
                (.widget, "Widget"), (.liveActivity, "Live Activity"), (.island, "Dynamic Island"),
            ])
            .padding(.horizontal, Space.s16)
            .padding(.bottom, Space.s8)
            ZStack {
                // Its pushes (Lock Screen widgets) go on the sheet's stack.
                WidgetGalleryView()
                    .environment(\.stateSurfaceActive, surface == .widget)
                    .tabLayer(surface == .widget)
                ActivityGalleryView(forms: [.lockScreen])
                    .tabLayer(surface == .liveActivity)
                ActivityGalleryView(forms: [.compact, .minimal, .expanded])
                    .tabLayer(surface == .island)
            }
            .animation(Motion.reduced(Motion.fade, reduceMotion), value: surface)
        }
        .page("State")
        .tracked(.screenViewed(.state))
    }
}

/// Usage for one computer at a time: the last active one, which the Usage widget shows too. A sheet over Settings, or over
/// the tab in front where a link or the widget opens it.
struct UsageSheet: View {
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    /// Picked here; also becomes the computer the Usage widget shows.
    @State private var picked: ComputerID?

    var body: some View {
        let store = picked.flatMap(accounts.store(for:)) ?? app.currentStore
        Group {
            if let store {
                UsageView()
                    .environment(store)
                    .id(store.computer.id)
            } else {
                EmptyState(title: "No computer yet", systemImage: "chart.bar",
                           message: "Usage shows up once a computer is connected.")
            }
        }
        .page("Usage") {
            if let store, accounts.computers.count > 1 {
                ComputerPicker(shown: store.computer) { id in
                    picked = id
                    UsageWidgets.select(id, in: accounts.storage)
                }
            }
        }
        // What failed here (a switch, a drag) shows over this sheet, not under it at the root,
        // where the same error clears with this one.
        .notice("Something went wrong", isPresented: Binding(
            get: { store?.lastError != nil }, set: { if !$0 { store?.lastError = nil } }
        ), message: store?.lastError)
        .tracked(.screenViewed(.usage))
    }
}

private struct PageTitle: View {
    let title: String
    let icon: String?

    var body: some View {
        HStack(spacing: Space.s8) {
            if let icon { Image(systemName: icon).font(.title2).accessibilityHidden(true) }
            Text(L10n.tr(title)).font(.body.weight(.semibold))
        }
        .foregroundStyle(Palette.text)
    }
}

extension View {
    /// Titles a page of a sheet: its first one beside the sheet's Close, one pushed over it beside the system's Back. The
    /// title follows the page's `icon`, where it has one.
    @ViewBuilder func page<Actions: View>(_ title: String, pushed: Bool = false, icon: String? = nil,
                                          @ViewBuilder actions: () -> Actions = { EmptyView() }) -> some View {
        if pushed {
            background(Palette.background)
                .navigationTitle(L10n.tr(title))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    if let icon {
                        ToolbarItem(placement: .principal) { PageTitle(title: title, icon: icon).accessibilityAddTraits(.isHeader) }
                    }
                    ToolbarItemGroup(placement: .topBarTrailing) { actions() }
                }
        } else {
            VStack(spacing: 0) {
                ModalHeader { PageTitle(title: title, icon: icon) } trailing: { actions() }
                self
            }
            .background(Palette.background)
        }
    }
}

private extension View {
    /// One tab's stack in the root ZStack: visible and interactive only while selected.
    func tabLayer(_ selected: Bool) -> some View {
        opacity(selected ? 1 : 0)
            .allowsHitTesting(selected)
            .accessibilityHidden(!selected)
    }
}
