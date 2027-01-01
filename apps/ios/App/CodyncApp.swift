import CodyncKit
import CodyncUI
import SwiftUI
import Observation
import UserNotifications
import WidgetKit

@main
struct CodyncApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @State private var app = AppStore.shared
    /// What the App Store has: greys out an update it doesn't have yet, reminds of newer ones.
    @State private var updates = AppUpdates()
    @Environment(\.scenePhase) private var scenePhase
    @AppStorage(Appearance.storageKey) private var appearance = Appearance.system
    @AppStorage("onboardingCompleted") private var onboardingCompleted = false
    @AppStorage(AppLanguage.storageKey, store: AppLanguage.defaults) private var appLanguageRaw = AppLanguage.system.rawValue
    init() {
        ListLayout.moveThreadsByStatus()
        // A tapped widget bot arrives as an intent, not a URL.
        OpenBotIntent.open = { AppStore.shared.open($0) }
        MuteCallIntent.run = { CallActivity.toggleMute(botId: $0) }
        EndCallIntent.run = { CallActivity.hangUp(botId: $0) }
        #if DEBUG
        UIStory.takePictures { AppStore.shared.reopen() }
        #endif
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .id("\(app.contextID)#\(app.generation)")
                // Outside the id: it stays open while the account under it changes.
                .codyncSheet(isPresented: Binding(
                    get: { (onboardingCompleted || app.account.isSignedIn) && app.account.showSwitcher },
                    set: { app.account.showSwitcher = $0 }
                )) { AccountSwitcherView() }
                .environment(app)
                .environment(app.accounts)
                .environment(app.account)
                .environment(\.customIconAccount, CustomIconAccount(
                    signedIn: app.account.isSignedIn, loading: app.account.isBusy || !app.account.isReady,
                    error: app.account.errorMessage,
                    signIn: { provider in Task { await app.account.signIn(provider: provider) } }))
                // A computer needs a newer app: its App Store page has the Update button.
                .environment(\.appUpdate, AppUpdateAction {
                    Analytics.shared.capture(.linkOpened(.appStore))
                    UIApplication.shared.open(AppStoreRelease.page)
                })
                .environment(updates)
                .tint(Palette.accent)
                .background(AppearanceWindow(appearance: appearance).frame(width: 0, height: 0))
                // A computer's screen pauses after a while with nobody touching the app.
                .recordsTouches()
                .putsKeyboardAway { Analytics.shared.capture(.keyboardStayed($0)) }
                .environment(\.locale, AppLanguage.locale(preference: AppLanguage(rawValue: appLanguageRaw) ?? .system))
                .onChange(of: appLanguageRaw) { _, _ in
                    WidgetCenter.shared.reloadAllTimelines()
                    AppDelegate.registerNotificationActions()
                }
                // No scroll indicators anywhere in the app.
                .scrollIndicators(.never)
                // An iPhone keeps its narrow layout: a large one counts as wide while the screen viewer, the one page that turns
                // with it (`OrientationLock`), is held sideways, and an iPad's bar of tabs would show as the viewer fades out.
                .transformEnvironment(\.horizontalSizeClass) { if UIDevice.current.userInterfaceIdiom == .phone { $0 = .compact } }
                .onChange(of: app.account.userID, initial: true) { _, userID in
                    app.switchAccount(to: userID)
                }
                .overlay {
                    if app.launching {
                        LaunchSplash(stores: app.accounts.computers.compactMap { app.accounts.store(for: $0.id) }) {
                            withAnimation(.easeOut(duration: 0.35)) { app.launching = false }
                        }
                    }
                }
                .onOpenURL { url in app.open(url) }
                .onChange(of: scenePhase, initial: true) { _, phase in
                    switch phase {
                    case .active: Analytics.shared.becameActive()
                    case .background: BackgroundTime.run("Analytics") { await Analytics.shared.enteredBackground() }
                    default: break
                    }
                    // Only leaving for the background disconnects; `.inactive` (Control Center,
                    // app switcher, system prompts) comes and goes too often to drop the link.
                    app.accounts.setActive(phase != .background)
                    // Back in the app: a computer may have joined the account meanwhile.
                    if phase == .active {
                        app.showIconBadge()
                        Task { await app.accounts.refreshCloud() }
                        Task { await updates.refresh() }
                    }
                }
                #if DEBUG
                .task {
                    // Simulator/UI-test pairing: SIMCTL_CHILD_CODYNC_PAIR_URL=codync://pair?...
                    if let s = ProcessInfo.processInfo.environment["CODYNC_PAIR_URL"], let p = Pairing(string: s) {
                        _ = try? await app.pair(p, via: .link)
                    }
                    // Cloud computer tests: SIMCTL_CHILD_CODYNC_TEST_SIGN_IN=<name>+clerk_test@example.com
                    if let email = ProcessInfo.processInfo.environment["CODYNC_TEST_SIGN_IN"] {
                        await app.account.signInTestAccount(email)
                    }
                    // Screenshots: CODYNC_OPEN_URL=codync://bot/<botId>?scope=local&computer=<id>, without the system prompt.
                    if let s = ProcessInfo.processInfo.environment["CODYNC_OPEN_URL"], let url = URL(string: s) {
                        try? await Task.sleep(for: .seconds(1))
                        app.open(url)
                    }
                    await LiveActivities.shared.previewIfRequested()
                    await SpeechCheck.runIfRequested()
                    if ProcessInfo.processInfo.environment["CODYNC_OPEN_SCREEN"] != nil {
                        try? await Task.sleep(for: .seconds(2))
                        app.currentStore?.screenRequest = ScreenRequest()
                    }
                }
                #endif
        }
    }
}

enum AppTab: Hashable, CaseIterable { case bots, threads, more }

/// One `AccountStore` per account context: switching accounts retires the old one so
/// in-flight work can't land on another user's screen or storage.
@MainActor
@Observable
final class AppStore {
    static let shared = AppStore()
    let account: AccountSession
    private(set) var accounts: AccountStore
    /// The signed-in account's cloud; nil when signed out or the build has no cloud.
    private(set) var cloud: CloudClient?
    private(set) var contextID: String
    /// Bumped by Start over so the whole UI is rebuilt, even though the local context keeps its id.
    private(set) var generation = 0
    var tab = AppTab.bots {
        didSet { if tab != .bots { accounts.cancelVoiceCallRequests() } }
    }

    /// The bot list or the thread list, under the page at its left.
    let drawer = Drawer()
    /// A page opened from the Bots tab's chat, or from the Threads tab's thread, stands over it; set to false, it closes.
    var chatCovered = false
    var threadCovered = false
    /// The Bots tab's chat, or the Threads tab's thread, is read back.
    var chatReadsBack = false
    var threadReadsBack = false
    /// The new thread's box is to take the keyboard, once.
    var typesThread = false
    /// The bot or group being made, from the bot list or an empty Bots tab.
    var creating: NewTarget?
    var showComputers = false
    /// The usage limits, opened by a link or a widget.
    var showUsage = false
    /// The pages open over the More tab's cards.
    var extensions: [ExtensionsPage] = []
    /// The computer the More tab shows. Nil follows the last active one.
    var extensionsComputer: ComputerID?
    /// Counts, for each tab, the taps on it that bring its page back to its start (the Bots tab's chat, to its newest message).
    var toStart: [AppTab: Int] = [:]
    /// While an account is being left: its stores stay open until its computers have been told.
    var leaving = false
    /// Cold launch with a computer to reach: the splash covers its connect and catch-up. Not over the sign-in
    /// screen, where signed-out computers wait to move into the account.
    var launching = false
    /// Decided now, before onboarding can finish this run (docs/features/whats-new.md).
    let whatsNew = WhatsNew(usedBefore: UserDefaults.standard.bool(forKey: "onboardingCompleted"))

    private init() {
        let session = AccountSession()
        // Keep the selected context while Clerk restores: background intents have no scene observer yet.
        let storage = SharedStore.Context(accountID: session.isReady ? session.userID : SharedStore.activeAccountID)
        SharedStore.activeAccountID = storage.accountID
        account = session
        Analytics.shared.userID = { [session] in session.userID }
        Analytics.shared.foregroundState = {
            let allowed = await PushRegistrar.shared.isAllowed()
            // Unreadable (WidgetKit's error carries nothing to act on): `app_opened` leaves the count out.
            let widgets = try? await WidgetCenter.shared.currentConfigurations().count
            return (allowed.map { $0 ? .allowed : .denied } ?? .notAsked, widgets)
        }
        CrashReports.shared.start()
        contextID = storage.id
        // First: adopting pairings saves computers, which would drop an old switch.
        SharedStore.Context.convertPushSwitches()
        let rescan = Self.adoptSignedOutPairings(into: storage)
        // Accounts Clerk hasn't restored by launch keep their computers' push on.
        SharedStore.Context.splitPushSwitch(from: .standard,
                                            into: Set([nil, storage.accountID] + session.accounts.map(\.id)).map { SharedStore.Context(accountID: $0) })
        (accounts, cloud) = Self.makeAccounts(storage, session: session)
        launching = !accounts.computers.isEmpty && (accounts.accountId != nil || !session.isConfigured)
        if rescan { accounts.lastError = Self.scanAgain }
    }

    var storage: SharedStore.Context { accounts.storage }

    /// The computer the Usage tab, widgets and "open screen" links act on: the last active one.
    var currentStore: BotStore? {
        accounts.storage.lastComputerId.flatMap(accounts.store(for:)) ?? accounts.computers.first.flatMap { accounts.store(for: $0.id) }
    }

    /// The computer the More tab's cards and pages are about.
    var extensionsStore: BotStore? { extensionsComputer.flatMap(accounts.store(for:)) ?? currentStore }

    /// Opens what a link, an alert or a shortcut leads to, in place of the sheets over the tabs and the drawer beside them. A
    /// sheet still on its way up arrives first: the system never draws a page pushed under it meanwhile.
    private func replaceSheets(_ open: @escaping () -> Void) {
        let replace = { [self] in
            closeSheets()
            open()
        }
        guard let rising = Self.risingSheet?.transitionCoordinator else { return replace() }
        rising.animate(alongsideTransition: nil) { _ in replace() }
    }

    private func closeSheets() {
        account.showSwitcher = false
        showComputers = false
        showUsage = false
        creating = nil
        drawer.close(.left)
    }

    /// The sheet on its way up, over the tabs or over another one.
    private static var risingSheet: UIViewController? {
        let window = UIApplication.shared.connectedScenes.lazy.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
        guard let root = window?.rootViewController else { return nil }
        return sequence(first: root, next: \.presentedViewController).first(where: \.isBeingPresented)
    }

    /// Opens a bot's chat on the Bots tab, in place of the page that may stand over it.
    func show(_ ref: BotReference) {
        replaceSheets { [self] in
            tab = .bots
            chatCovered = false
            accounts.show(ref)
        }
    }

    /// Opens the chat of the bot tapped in the drawer.
    func choose(_ ref: BotReference) {
        drawer.close(.row)
        show(ref)
    }

    /// Opens a thread on the Threads tab, once its computer has it.
    func show(_ thread: ThreadReference) {
        replaceSheets { [self] in
            tab = .threads
            threadCovered = false
            accounts.show(thread)
        }
    }

    /// Opens the thread tapped in the drawer.
    func choose(_ thread: ThreadTarget) {
        drawer.close(.row)
        threadCovered = false
        accounts.show(thread)
    }

    /// Opens a new thread on the Threads tab in front, with the keyboard up where the user asked for one by name.
    func startThread(by place: AnalyticsEvent.NewThreadPlace) {
        Analytics.shared.capture(.newThreadOpened(place))
        drawer.close(.new)
        threadCovered = false
        typesThread = place != .tab
        accounts.startThread()
    }

    /// Opens the chat of `item`, at the card `task` waits on when it needs the user.
    func openChat(of item: RosterItem, at task: WorkTask) {
        if task.asksInChat { accounts.store(for: item.ref.computerId)?.requestCard(of: item.bot.id, task: task) }
        choose(item.ref)
    }

    func openDetails(of item: RosterItem, on page: DetailsTab) {
        accounts.store(for: item.ref.computerId)?.requestDetails(of: item.bot.id, on: page)
        choose(item.ref)
    }

    /// Opens the More tab at `pages`, on one computer.
    func showExtensions(_ pages: [ExtensionsPage], on computerId: ComputerID?) {
        replaceSheets { [self] in
            extensionsComputer = computerId
            extensions = pages
            tab = .more
        }
    }

    /// Opens the workflows of one computer, and one of them (at one run, or one step's) when `workflowId` is set.
    func showWorkflows(on computerId: ComputerID, workflowId: String? = nil, runId: String? = nil, stepId: String? = nil) {
        showExtensions([.workflows] + (workflowId.map { [.workflow($0, runId: runId, stepId: stepId, link: UUID())] } ?? []), on: computerId)
    }

    func switchAccount(to userID: String?) {
        let storage = SharedStore.Context(accountID: userID)
        guard storage.id != contextID, !leaving else { return }
        accounts.retire()
        PushRegistrar.shared.deactivate()
        LiveActivities.shared.endAll()
        let rescan = Self.adoptSignedOutPairings(into: storage)
        SharedStore.activeAccountID = userID
        storage.bots = []
        contextID = storage.id
        leavePlaces()
        (accounts, cloud) = Self.makeAccounts(storage, session: account)
        if rescan { accounts.lastError = Self.scanAgain }
        BotsWidgetFeed.reset()
        IconBadge.show(0)
        WidgetCenter.shared.reloadAllTimelines()
    }

    /// What was open, back to how the app opens: an account or computers left behind take their pages along.
    private func leavePlaces() {
        tab = .bots
        drawer.close(.left)
        drawer.fillsScreen = false
        chatCovered = false
        threadCovered = false
        typesThread = false
        creating = nil
        showComputers = false
        showUsage = false
        extensions = []
        extensionsComputer = nil
    }

    /// Settings → Start over: signs out of every account and forgets every computer, key and cache
    /// on this iPhone, then shows the welcome again. The computers keep their bots and chats.
    func startOver() async {
        // The open account's computers and cloud drop this iPhone; every account's keys go regardless, those signed
        // out here too (signing out keeps them).
        await handBack(cloud: cloud)
        await account.signOutAll()
        accounts.retire()
        PushRegistrar.shared.deactivate()
        LiveActivities.shared.endAll()
        SharedStore.eraseAll()
        let storage = SharedStore.Context(accountID: nil)
        storage.bots = []
        SharedStore.activeAccountID = nil
        UserDefaults.standard.set(false, forKey: "onboardingCompleted")
        UserDefaults.standard.set(false, forKey: "withoutAccount")
        account.showSwitcher = false
        leavePlaces()
        contextID = storage.id
        (accounts, cloud) = Self.makeAccounts(storage, session: account)
        generation += 1
        BotsWidgetFeed.reset()
        IconBadge.show(0)
        WidgetCenter.shared.reloadAllTimelines()
    }

    /// A scanned, pasted or opened pairing link, or a short code typed from the computer, which the cloud
    /// turns into its link; one that can't be read is recorded before it's shown.
    func pairing(from text: String) async throws -> Pairing {
        do {
            guard let code = Pairing.shortCode(text) else { return try Pairing.parse(text) }
            guard let cloud else { throw AccountStore.signInForShortCode }
            return try Pairing.parse(try await cloud.pairingLink(code: code))
        } catch {
            throw pairingFailed(error)
        }
    }

    /// The answer to `AccountStore.askToPair`'s question.
    func answerPairingLink(_ answer: AnalyticsEvent.PairingLinkAnswer) {
        guard let asked = accounts.answerPairingLink(answer) else { return }
        let accounts = accounts
        Task {
            do { _ = try await pair(asked, via: .link) } catch { accounts.lastError = error.localizedDescription }
        }
    }

    /// `via`: `qr` scanned or pasted here, `link` opened from outside the app and agreed to.
    func pair(_ pairing: Pairing, via: AnalyticsEvent.PairVia) async throws -> Computer {
        do {
            let computer = try await accounts.pair(pairing, deviceName: UIDevice.current.name, platform: "ios")
            Analytics.shared.capture(.computerPaired(via: via, computer: computer.id))
            return computer
        } catch {
            throw pairingFailed(error)
        }
    }

    /// Records why pairing failed (nothing when it was called off) and hands the error on.
    private func pairingFailed(_ error: any Error) -> any Error {
        if let event = AnalyticsEvent.pairingFailure(error) { Analytics.shared.capture(event) }
        return error
    }

    func open(_ url: URL) {
        if url.scheme == Bundle.main.bundleIdentifier {
            Task { await account.handle(url) }
            return
        }
        guard url.scheme == AppEnvironment.current.urlScheme else { return }
        switch url.host() {
        case "pair":
            // From a page, a message or the Camera app: `RootView` asks before it pairs.
            let accounts = accounts
            Task {
                do { accounts.askToPair(try await pairing(from: url.absoluteString)) } catch { accounts.lastError = error.localizedDescription }
            }
        case "bot":
            guard let ref = storage.reference(from: url), accounts.store(for: ref.computerId) != nil else { return }
            show(ref)
        case "plugins":
            showExtensions([.marketplace], on: currentStore?.computer.id)
        // Both over the tab in front, which stays as it was.
        case "usage":
            replaceSheets { [self] in showUsage = true }
        case "computers":
            replaceSheets { [self] in showComputers = true }
        case "screen":
            currentStore?.screenRequest = ScreenRequest()
        case "workflows":
            let path = url.path(percentEncoded: false).trimmingCharacters(in: CharacterSet(charactersIn: "/"))
            let computer = accounts.computers.first { accounts.store(for: $0.id)?.connection == .online }?.id
                ?? accounts.computers.first?.id
            guard let computer else { return }
            showWorkflows(on: computer, workflowId: path.isEmpty ? nil : path)
        default:
            break
        }
    }

    /// The app icon's badge from the active context's snapshot: on every roster change, back in the app (an
    /// alert may have set it while away) and when its Settings switch flips.
    func showIconBadge() { Self.showIconBadge(accounts) }

    private static func showIconBadge(_ accounts: AccountStore) {
        IconBadge.show(IconBadge.settled(behind: accounts.computersBehind, in: accounts.storage))
    }

    private static func makeAccounts(_ storage: SharedStore.Context, session: AccountSession) -> (AccountStore, CloudClient?) {
        let identity = storage.accountID == nil ? nil : try? DeviceIdentity.load(context: storage)
        let cloud = session.cloudClient(for: storage.accountID, identity: identity)
        let accounts = accountStore(storage, cloud)
        accounts.onConnected = { store in
            PushRegistrar.shared.syncDevice(with: store)
            store.onUsageChanged = { _, _ in WidgetCenter.shared.reloadTimelines(ofKind: "CodyncUsage") }
        }
        accounts.onBotUpdated = { ref, bot in LiveActivities.shared.update(ref, bot: bot) }
        accounts.onRosterChanged = { [weak accounts] roster in
            // The snapshot the widgets and the icon badge read: the active context's roster only.
            if storage.id == SharedStore.activeContext.id {
                // With each computer's box of threads without a bot: the icon badge counts the cards waiting there too.
                // Its conversations between bots too, for their waiting cards and a notification's name.
                storage.bots = (roster + (accounts?.plainBoxes ?? []) + (accounts?.conversations ?? [])).map { BotSnapshot(computerId: $0.ref.computerId, bot: $0.bot.kept) }
                BotsWidgetFeed.update(roster, scope: storage.id)
                if let accounts { showIconBadge(accounts) }
            }
            if roster.isEmpty {
                LiveActivities.shared.endAll()
                WidgetCenter.shared.reloadAllTimelines()
            }
        }
        accounts.onSent = { [weak accounts] ref, bot, progress in
            guard let store = accounts?.store(for: ref.computerId) else { return }
            LiveActivities.shared.sent(ref, bot: bot, progress: progress, store: store)
        }
        // Signed in: make this iPhone known to the account, then list its computers.
        if cloud != nil { Task { [weak accounts] in await accounts?.refreshCloud() } }
        return (accounts, cloud)
    }

    private static func accountStore(_ storage: SharedStore.Context, _ cloud: CloudClient?) -> AccountStore {
        #if DEBUG
        // The made-up computers the app's pictures are taken of.
        if let story = UIStory.current { return story.accounts() }
        #endif
        return AccountStore(storage: storage, cloud: cloud)
    }

    #if DEBUG
    /// The app as it opens, for the next picture of the made-up computers.
    func reopen() -> AccountStore {
        accounts.retire()
        account.showSwitcher = false
        leavePlaces()
        (accounts, cloud) = Self.makeAccounts(storage, session: account)
        generation += 1
        return accounts
    }
    #endif

    /// Takes back this iPhone's account access to a computer (its grant), and forgets the computer here.
    /// Also the way out when an earlier install was approved but this one never checked the code.
    func revokeAccess(_ id: ComputerID) async {
        guard let cloud else { return }
        let accounts = accounts
        do {
            try await cloud.revokeDeviceAccess(id)
            accounts.forget(id)
            await accounts.refreshCloud()
        } catch {
            accounts.lastError = error.localizedDescription
        }
    }

    /// Forgets a computer here. Approved through the account, its grant goes too, or it would come
    /// straight back as an account row; a failed revoke (offline) still forgets it, and its error says
    /// why the grant stayed.
    func removeComputer(_ id: ComputerID) async {
        let accounts = accounts
        if accounts.cloudComputers.first(where: { $0.computerId == id })?.isGranted == true { await revokeAccess(id) }
        // A revoke that went through forgot it already.
        if accounts.computers.contains(where: { $0.id == id }) { accounts.forget(id) }
    }

    /// A computer's notification level: saved here, then the computer is told what to send this iPhone, or to stop.
    func setNotificationLevel(_ id: ComputerID, _ level: NotificationLevel) {
        accounts.setNotificationLevel(id, level)
        let store = accounts.store(for: id)
        if let store { PushRegistrar.shared.syncDevice(with: store) }
        // A computer without levels only has the switch.
        Analytics.shared.capture(store?.hello?.notificationLevels == true
            ? .notificationLevelSet(level) : .settingChanged(.push, on: level != .off))
    }

    func setIconBadge(_ on: Bool) {
        SharedStore.defaults.set(on, forKey: IconBadge.enabledKey)
        showIconBadge()
        Analytics.shared.capture(.settingChanged(.iconBadge, on: on))
    }
}

final class AppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        Self.registerNotificationActions()
        #if DEBUG
        PushRegistrar.shared.verifyDeliveryIfRequested()
        #endif
        return true
    }

    /// The buttons under a notification, in the app's language: registered again when that changes.
    static func registerNotificationActions() {
        let open = UNNotificationAction(identifier: "openConversation", title: L10n.tr("Open conversation"), options: [.foreground])
        let review = UNNotificationAction(identifier: "reviewRequest", title: L10n.tr("Review request"), options: [.foreground])
        UNUserNotificationCenter.current().setNotificationCategories([
            UNNotificationCategory(identifier: "done", actions: [open], intentIdentifiers: []),
            UNNotificationCategory(identifier: "needsInput", actions: [review], intentIdentifiers: []),
            UNNotificationCategory(identifier: "failed", actions: [open], intentIdentifiers: []),
        ])
    }

    /// Portrait, except while the screen viewer is open.
    func application(_ application: UIApplication, supportedInterfaceOrientationsFor window: UIWindow?) -> UIInterfaceOrientationMask {
        OrientationLock.mask
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        Task { @MainActor in PushRegistrar.shared.didRegister(token: deviceToken) }
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
                                          withCompletionHandler completionHandler: @escaping @Sendable () -> Void) {
        let info = response.notification.request.content.userInfo
        let ctx = info["ctx"] as? String
        let computerId = info["computerId"] as? String
        let botId = info["botId"] as? String
        let workflowId = info["workflowId"] as? String
        let threadId = (info["threadId"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        let runId = (info["runId"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        // A step's push names its run, or only the step when it ran on its own.
        let stepId = runId == nil ? (info["stepId"] as? String).flatMap { $0.isEmpty ? nil : $0 } : nil
        let kind = AnalyticsEvent.NotificationKind(category: response.notification.request.content.categoryIdentifier)
        // UIKit saves application state from this completion. The async delegate
        // bridge can complete off the main thread even after MainActor.run.
        Task { @MainActor in
            defer { completionHandler() }
            if let kind { Analytics.shared.capture(.notificationOpened(kind)) }
            guard let ctx, let computerId else { return }
            // Only open it in the account it was sent to, on a computer that account still has.
            let accounts = AppStore.shared.accounts
            guard ctx == accounts.storage.id, accounts.store(for: computerId) != nil else { return }
            if let workflowId, !workflowId.isEmpty {
                AppStore.shared.showWorkflows(on: computerId, workflowId: workflowId, runId: runId, stepId: stepId)
                return
            }
            guard let botId else { return }
            if let threadId {
                AppStore.shared.show(ThreadReference(computerId: computerId, botId: botId, name: .thread(threadId)))
            } else {
                AppStore.shared.show(BotReference(accountId: accounts.accountId, computerId: computerId, botId: botId))
            }
        }
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        // The chat already shows it live.
        []
    }
}

/// Background time for work that has to finish after the app leaves the screen (the analytics
/// batch); without it iOS suspends the app with the work half done.
@MainActor
private final class BackgroundTime {
    private var id = UIBackgroundTaskIdentifier.invalid

    static func run(_ name: String, _ work: @escaping @MainActor @Sendable () async -> Void) {
        let time = BackgroundTime()
        let task = Task { await work() }
        // Out of time: give the work up rather than have iOS end the app for overrunning.
        time.id = UIApplication.shared.beginBackgroundTask(withName: name) { task.cancel(); time.end() }
        Task { await task.value; time.end() }
    }

    private func end() {
        guard id != .invalid else { return }
        UIApplication.shared.endBackgroundTask(id)
        id = .invalid
    }
}

/// Asks WidgetKit to redraw the Bots widget (from the snapshot in `SharedStore`) only when
/// something the widget shows changes (who is working / needs you / unread).
@MainActor
enum BotsWidgetFeed {
    private struct Snapshot: Equatable {
        let computerId: ComputerID
        let id: String
        let name: String
        let shape: String
        let color: String
        let status: String
        let activity: String
        let message: String?
        let lastAt: Int64

        init(_ bot: Bot, computerId: ComputerID) {
            self.computerId = computerId
            id = bot.id; name = bot.name; shape = bot.avatarShape; color = bot.avatarColor
            status = bot.status; activity = bot.activity; message = bot.lastMessage; lastAt = bot.lastAt
        }
    }
    private static var shown: [Snapshot]?
    private static var scope: String?

    static func reset() { shown = nil; scope = nil }

    static func update(_ roster: [RosterItem], scope currentScope: String) {
        let signature = roster.filter { !$0.bot.hidden }.map { Snapshot($0.bot, computerId: $0.ref.computerId) }
        guard signature != shown || scope != currentScope else { return }
        shown = signature
        scope = currentScope
        WidgetCenter.shared.reloadTimelines(ofKind: "CodyncBots")
        WidgetCenter.shared.reloadTimelines(ofKind: "CodyncTeam")
        ControlCenter.shared.reloadControls(ofKind: "CodyncLeadBot")
    }
}
