import CodyncKit
import CodyncUI
import SwiftUI
import WidgetKit

struct RootView: View {
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @Environment(AccountSession.self) private var account
    @AppStorage("onboardingCompleted") private var onboardingCompleted = false
    /// Chose to go on without signing in (docs/architecture/connections/sign-in-and-pairing.md); signing in or starting
    /// over ends it.
    @AppStorage("withoutAccount") private var withoutAccount = false
    /// The Bots tab's computers left out, its section order and layout, which the Threads tab follows.
    @AppStorage("hiddenComputers") private var hiddenComputers = ""
    @AppStorage("rosterSectionOrder") private var sectionOrderData = Data()
    @AppStorage(ListLayout.botsByComputer) private var botsByComputer = true
    @AppStorage(MergedRoster.storageKey) private var mergedOrder = ""
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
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

    /// The open bot, as a NavigationStack path.
    private var path: Binding<[BotReference]> {
        Binding(get: { accounts.selection.map { [$0] } ?? [] }, set: { accounts.selection = $0.last })
    }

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
        .codyncSheet(isPresented: Bindable(app).showStatus) { StateTab() }
        .codyncSheet(isPresented: Bindable(app).showUsage) { UsageSheet() }
        .codyncSheet(item: Binding(get: { app.marketplace.map(MarketplaceTarget.init) }, set: { app.marketplace = $0?.computerId })) { target in
            // Each computer has its own; it's opened from that computer's heading or row.
            if let store = accounts.store(for: target.computerId) {
                MarketplaceView()
                    .environment(store)
            }
        }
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

    /// The system tab bar; every tab stays alive (scroll position, open chat) and the bar hides while a
    /// chat is open.
    private var tabs: some View {
        let threads = accounts.threadRoster(hidden: hiddenComputers, sectionOrder: RosterSectionOrder(data: sectionOrderData),
                                            merged: botsByComputer ? nil : mergedOrder)
        // A dot, no count: the highest of the shown bots' chats, and of the threads the user started.
        let shown = ComputerSelection(all: accounts.computers.map(\.id), hidden: hiddenComputers).shown
        let botsDot = accounts.roster(of: Set(shown)).highestDot(\.bot.dot)
        let threadsDot = ThreadSections.dot(in: threads) { $0.bot }
        return TabView(selection: Bindable(app).tab) {
            Tab(L10n.tr("Bots"), image: "bot", value: AppTab.bots) {
                NavigationStack(path: path) {
                    BotListView()
                        .safeAreaInset(edge: .bottom, spacing: 0) { AccessBanners() }
                        // The list decides the bar, from the open chat: hidden on the chat itself, it came back only
                        // once Back's transition had ended. The selection clears as Back starts, so the bar comes back
                        // with the transition.
                        .toolbar(accounts.selection == nil ? .visible : .hidden, for: .tabBar)
                        .navigationDestination(for: BotReference.self) { ref in
                            ChatScreen(ref: ref)
                        }
                }
            }
            .tabDot(botsDot)
            Tab(L10n.tr("Threads"), systemImage: "checklist", value: AppTab.threads) {
                ThreadsTab(roster: threads)
                    .safeAreaInset(edge: .bottom, spacing: 0) { AccessBanners() }
            }
            .tabDot(threadsDot)
            Tab(L10n.tr("Workflows"), image: "workflow", value: AppTab.workflows) {
                WorkflowsTab()
                    .safeAreaInset(edge: .bottom, spacing: 0) { AccessBanners() }
            }
            Tab(L10n.tr("Browser"), systemImage: "globe", value: AppTab.browser) {
                NavigationStack {
                    BrowserManager()
                        .listTitle(L10n.tr("Browser"), over: .words(accounts.connectionSummary(hidden: "")))
                        .toolbar { ToolbarItem(placement: .topBarLeading) { AccountSwitcherButton() } }
                }
                .safeAreaInset(edge: .bottom, spacing: 0) { AccessBanners() }
            }
            Tab(L10n.tr("Settings"), systemImage: "gearshape", value: AppTab.settings) {
                SettingsView()
                    .safeAreaInset(edge: .bottom, spacing: 0) { AccessBanners() }
            }
        }
        .tint(Palette.text)
        .tabDots([0: botsDot, 1: threadsDot])
        .tracked(.screenViewed(screen))
        // Opening a bot (notification, widget, link) always lands on the Bots tab.
        .onChange(of: accounts.selection) { _, ref in
            if ref != nil { app.tab = .bots }
        }
        // Over the tabs once the launch splash is gone, never over welcome or setup.
        .codyncSheet(isPresented: Binding(get: { app.whatsNew.isPresented && !app.launching },
                                          set: { app.whatsNew.isPresented = $0 })) {
            WhatsNewSheet(announcements: app.whatsNew.due)
                .onAppear { app.whatsNew.shown() }
        }
    }

    private var screen: AnalyticsEvent.Screen {
        switch app.tab {
        case .bots: .bots
        case .threads: .allWork
        case .workflows: .workflows
        case .browser: .browserSessions
        case .settings: .settings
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

/// A conversation, talking to the computer the bot lives on.
private struct ChatScreen: View {
    let ref: BotReference
    @Environment(AccountStore.self) private var accounts

    var body: some View {
        if let store = accounts.store(for: ref.computerId) {
            ChatView(botId: ref.botId)
                .environment(store)
        } else {
            VStack(spacing: 0) {
                ScreenHeader { BackButton { accounts.selection = nil } } title: { EmptyView() } trailing: { EmptyView() }
                EmptyState(title: "This computer was removed", systemImage: "desktopcomputer.trianglebadge.exclamationmark")
            }
            .background(Palette.background)
            .hidesSystemNavigationBar()
        }
    }
}

/// Where your bots show up outside the app: Widget, Live Activity and Dynamic Island,
/// each designed and switched on here.
private struct StateTab: View {
    enum Surface: Hashable { case widget, liveActivity, island }

    @Environment(AppStore.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    // Screenshots: CODYNC_STATE_SURFACE=widget|liveActivity|island opens the tab on that gallery.
    @State private var surface: Surface = {
        #if DEBUG
            switch ProcessInfo.processInfo.environment["CODYNC_STATE_SURFACE"] {
            case "liveActivity": return .liveActivity
            case "island": return .island
            default: return .widget
            }
        #else
            return .widget
        #endif
    }()

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("State")
            SegmentedChoice(selection: $surface, options: [
                (.widget, "Widget"), (.liveActivity, "Live Activity"), (.island, "Dynamic Island"),
            ])
            .padding(.horizontal, Space.s16)
            .padding(.bottom, Space.s8)
            ZStack {
                // Its pushes (Lock Screen widgets) go on the sheet's stack.
                WidgetGalleryView()
                    .environment(\.stateSurfaceActive, app.showStatus && surface == .widget)
                    .tabLayer(surface == .widget)
                ActivityGalleryView(forms: [.lockScreen])
                    .tabLayer(surface == .liveActivity)
                ActivityGalleryView(forms: [.compact, .minimal, .expanded])
                    .tabLayer(surface == .island)
            }
            .animation(Motion.reduced(Motion.fade, reduceMotion), value: surface)
        }
        .background(Palette.background)
        .tracked(.screenViewed(.state))
    }
}

/// Usage for one computer at a time (opened from the Settings tab's Usage card): the last active one, which the Usage
/// widget shows too.
private struct UsageSheet: View {
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    /// Picked here; also becomes the computer the Usage widget shows.
    @State private var picked: ComputerID?

    var body: some View {
        let store = picked.flatMap(accounts.store(for:)) ?? app.currentStore
        VStack(spacing: 0) {
            ModalHeader("Usage") {
                if let store, accounts.computers.count > 1 {
                    DropdownMenu {
                        accounts.computers.map { computer in
                            MenuItem(computer.name, selected: computer.id == store.computer.id) {
                                picked = computer.id
                                accounts.storage.lastComputerId = computer.id
                                WidgetCenter.shared.reloadTimelines(ofKind: "CodyncUsage")
                            }
                        }
                    } label: {
                        ComputerBadge(store.computer, size: 28)
                    }
                    .accessibilityLabel(L10n.fill(L10n.tr("Computer: {name}"), ["name": store.computer.name]))
                }
            }
            if let store {
                UsageView()
                    .environment(store)
                    .id(store.computer.id)
            } else {
                EmptyState(title: "No computer yet", systemImage: "chart.bar",
                           message: "Usage shows up once a computer is connected.")
            }
        }
        .background(Palette.background)
        // What failed here (a switch, a drag) shows over this sheet, not under it at the root,
        // where the same error clears with this one.
        .notice("Something went wrong", isPresented: Binding(
            get: { store?.lastError != nil }, set: { if !$0 { store?.lastError = nil } }
        ), message: store?.lastError)
        .tracked(.screenViewed(.usage))
    }
}

/// A centered icon, title and optional line: what a screen shows when it has nothing yet.
struct EmptyState: View {
    let title: String
    /// A symbol, or a resizable asset (the Workflows mark), shown 40 points high.
    let image: Image
    var message: String?

    init(title: String, systemImage: String, message: String? = nil) {
        self.init(title: title, image: Image(systemName: systemImage), message: message)
    }

    init(title: String, image: Image, message: String? = nil) {
        self.title = title
        self.image = image
        self.message = message
    }

    var body: some View {
        VStack(spacing: Space.s8) {
            image.font(.system(size: 40)).aspectRatio(contentMode: .fit).frame(height: 40).foregroundStyle(Palette.tertiary)
            Text(L10n.tr(title)).font(.title3.weight(.semibold)).foregroundStyle(Palette.text)
            if let message {
                Text(L10n.tr(message)).font(.subheadline).foregroundStyle(Palette.secondary)
            }
        }
        .multilineTextAlignment(.center)
        .padding(Space.s24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// A page's title row inside a modal: the close button on the modal's first page,
/// a back button once pushed inside it.
struct PageHeader<Trailing: View>: View {
    let title: String
    var pushed = false
    var icon: String?
    let trailing: Trailing
    @Environment(\.dismiss) private var pop

    init(_ title: String, pushed: Bool = false, icon: String? = nil, @ViewBuilder trailing: () -> Trailing) {
        self.title = title
        self.pushed = pushed
        self.icon = icon
        self.trailing = trailing()
    }

    var body: some View {
        if pushed {
            ScreenHeader {
                BackButton { pop() }
            } title: {
                headerTitle
            } trailing: {
                trailing
            }
        } else {
            ModalHeader { headerTitle } trailing: { trailing }
        }
    }
}

private extension PageHeader {
    var headerTitle: some View {
        HStack(spacing: Space.s8) {
            if let icon {
                Image(systemName: icon).font(.title2).accessibilityHidden(true)
            }
            Text(L10n.tr(title)).font(.body.weight(.semibold))
        }
        .foregroundStyle(Palette.text)
    }
}

extension PageHeader where Trailing == EmptyView {
    init(_ title: String, pushed: Bool = false, icon: String? = nil) { self.init(title, pushed: pushed, icon: icon) { EmptyView() } }
}

extension View {
    /// Tops a screen with its `PageHeader`: a modal's first page in the system bar, a pushed page in place of it.
    @ViewBuilder func page(_ title: String, pushed: Bool = false, icon: String? = nil) -> some View {
        let page = VStack(spacing: 0) {
            PageHeader(title, pushed: pushed, icon: icon)
            self
        }
        .background(Palette.background)
        if pushed { page.hidesSystemNavigationBar() } else { page }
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

/// Access requests still waiting after their sheet closed: the code to check, until the computer answers.
private struct AccessBanners: View {
    @Environment(AccountStore.self) private var accounts

    var body: some View {
        VStack(spacing: Space.s8) {
            ForEach(Array(accounts.pendingAccess.values).sorted { $0.requestId < $1.requestId }) { ticket in
                let computer = accounts.cloudComputers.first { $0.computerId == ticket.computerId }
                let name = computer?.name ?? L10n.tr("Your computer")
                HStack(spacing: Space.s12) {
                    Spinner(size: 16)
                    VStack(alignment: .leading, spacing: Space.s2) {
                        if computer?.cloud != nil {
                            // A cloud computer approves this iPhone by itself: no code to check.
                            Text(L10n.tr("Connecting to \(name)…")).font(.subheadline.weight(.medium)).foregroundStyle(Palette.text)
                        } else {
                            Text(L10n.tr("Approve on \(name)")).font(.subheadline.weight(.medium)).foregroundStyle(Palette.text)
                            Text(verbatim: "\(L10n.tr("Code")) \(ticket.code.prefix(3)) \(ticket.code.suffix(3))")
                                .font(.footnote.monospacedDigit()).foregroundStyle(Palette.secondary)
                        }
                    }
                    Spacer(minLength: Space.s8)
                    IconButton("Cancel request", systemImage: "xmark") {
                        Task { await accounts.cancelAccess(ticket.computerId) }
                    }
                }
                .padding(.leading, Space.s14)
                .padding(.trailing, Space.s6)
                .padding(.vertical, Space.s8)
                .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .padding(.horizontal, Space.s16)
        .padding(.bottom, accounts.pendingAccess.isEmpty ? 0 : Space.s8)
        .animation(Motion.layout, value: accounts.pendingAccess.keys.sorted())
        .accessibilityElement(children: .contain)
    }
}

/// The marketplace sheet's item, so it keeps its computer while sliding away.
private struct MarketplaceTarget: Identifiable {
    let computerId: ComputerID
    var id: String { "marketplace" }
}
