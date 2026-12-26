import CodyncKit
import SwiftUI

/// The details sheet's pages, as on the desktop inspector.
public enum DetailsTab: Hashable, Sendable {
    case details, computer, library, memory, settings
}

/// What to open the details sheet on.
struct DetailsRequest: Identifiable {
    let id = UUID()
    var tab: DetailsTab = .details
    /// A routine to open in its editor (Details page).
    var routineId: String?
    /// Another bot's details than the chat's: a group member's, from its notice.
    var botId: String?

    /// A bot's settings: its fallbacks and its sandbox (a failure notice's buttons).
    static func settings(of botId: String) -> DetailsRequest {
        DetailsRequest(tab: .settings, botId: botId)
    }
}

/// A bot's details (Grok Bot's): who it is, then what it does (Details), its computer, library, memory and how it
/// is set up (Settings). A Threads or Recent row pushes its task's thread chat (`ThreadChatView`) inside the sheet, with
/// Back and the system's swipe back.
/// Settings save as you edit.
struct BotDetailsView: View {
    let botId: String
    let routineId: String?
    /// Shows the card in the bot's chat that a task waits on; nil where the details aren't over that chat.
    let openCard: ((WorkTask) -> Void)?
    /// An artifact picked in the Library, for the chat's viewer.
    let openArtifact: (ArtifactTarget) -> Void
    @State var tab: DetailsTab
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var form: AutosavedDraft?
    @State private var saveError: String?
    /// Off once the page closes: a save that fails after that shows over the app instead.
    @State private var presence = PagePresence()
    /// The save waiting for a pause in the edits, dropped by the next one.
    @State private var pending: Task<Void, Never>?
    /// The save on the way: never dropped (the host applies it anyway), and awaited before the next one.
    @State private var saving: Task<Void, Never>?
    @State private var template: EditorRequest?
    /// The memory page's data and the section its tabs picked.
    @State private var memory: MemoryStore?
    @State private var memorySection: MemoryCard.Section = .bot
    /// The task whose thread chat is pushed over the pages.
    @State private var thread: WorkTask?
    /// Where the pages' one scroll is, and the height of the avatar and name above the tabs: scrolled past it, the tabs
    /// are pinned and the page has scrolled under them.
    @State private var scroll = ScrollPosition(edge: .top)
    @State private var identityHeight: CGFloat = 0
    @State private var underTabs = false
    /// Counts a blank sheet once it has stayed a moment (`detailsPageOutOfView`).
    @State private var outOfView: Task<Void, Never>?

    init(botId: String, request: DetailsRequest, openCard: ((WorkTask) -> Void)? = nil, openArtifact: @escaping (ArtifactTarget) -> Void) {
        self.botId = botId
        self.openCard = openCard
        self.openArtifact = openArtifact
        routineId = request.routineId
        _tab = State(initialValue: request.tab)
    }

    private var bot: Bot? { model.bots[botId] }

    var body: some View {
        // In the stack `.codyncSheet` gives it.
        pages
            .toolbar { actions }
            .navigationBarTitleDisplayMode(.inline)
            .showsSystemBar()
            // The page scrolls under an opaque bar, so nothing shows between the corner buttons and the pinned tabs.
            .toolbarBackground(Palette.background, for: .navigationBar)
            .toolbarBackgroundVisibility(.visible, for: .navigationBar)
            .navigationDestination(item: $thread) { ThreadChatView(botId: botId, task: $0, showsDetails: false) }
        // What the computer refused here (a message to a thread, a row's action) shows over this sheet, not under it
        // at the root, where the same error clears with this one.
        .notice("Something went wrong", isPresented: Binding(
            get: { model.lastError != nil }, set: { if !$0 { model.lastError = nil } }
        ), message: model.lastError)
    }

    private var pages: some View {
        ScrollView {
            LazyVStack(spacing: 0, pinnedViews: .sectionHeaders) {
                if let bot {
                    identity(bot).onGeometryChange(for: CGFloat.self) { $0.size.height } action: { identityHeight = $0 }
                }
                Section {
                    page.padding(.top, Space.s12)
                        .environment(\.cardStyle, .outlined)
                        .environment(\.pluginNoteLines, 2)
                } header: {
                    // The tabs are pinned, so out of view the sheet is blank: its scroll sits past the page's end. The
                    // frame between picking a page and the scroll back is blank too, so only one that stays counts.
                    tabs.onScrollVisibilityChange(threshold: 0.01) { shown in
                        outOfView?.cancel()
                        guard !shown else { return }
                        outOfView = Task {
                            try? await Task.sleep(for: .seconds(1))
                            if !Task.isCancelled { Analytics.shared.capture(.detailsPageOutOfView) }
                        }
                    }
                }
            }
            .padding(.horizontal, Space.s20)
            .padding(.bottom, Space.s24)
        }
        .scrollPosition($scroll)
        .onScrollGeometryChange(for: Bool.self) { $0.contentOffset.y + $0.contentInsets.top > identityHeight } action: {
            underTabs = $1
        }
        // The pages share one scroll: a page (or memory section) picked while the last one was scrolled far down
        // starts at its own top, under the pinned tabs, not at the old offset past its end (a blank sheet until scrolled).
        .onChange(of: tab) { toPageTop() }
        .onChange(of: memorySection) { toPageTop() }
        .scrollDismissesKeyboard(.interactively)
        .background(Palette.background)
        .tracked(.screenViewed(.botDetails))
        .task(id: botId) { form = bot.map(AutosavedDraft.init) }
        // A change made elsewhere (a bot that manages the team, another device) replaces each field not edited here.
        .onChange(of: bot.map(BotDraft.init)) {
            if let bot, bot.id == form?.draft.id { form?.follow(bot) }
        }
        .onChange(of: form?.draft) { autosave() }
        .onAppear { presence.shown = true }
        .onDisappear { presence.shown = false }
        .codyncSheet(item: $template) { BotTemplateView(draft: $0.draft) }
    }

    private func toPageTop() {
        if underTabs { scroll.scrollTo(y: identityHeight) }
    }

    /// The pages' tabs (and the memory page's own), pinned under the corner buttons while the page scrolls.
    private var tabs: some View {
        VStack(spacing: Space.s6) {
            TabChoice(selection: $tab, options: [(.details, "Details"), (.computer, "Computer")]
                + (model.hasLibrary ? [(.library, "Library")] : []) + [(.memory, "Memory"), (.settings, "Settings")])
            if tab == .memory { MemoryTabs(botId: botId, memory: memory, section: $memorySection) }
        }
        .padding(.vertical, Space.s8)
        .frame(maxWidth: .infinity)
        .background(Palette.background)
    }

    /// The system bar's corner buttons: Close, and Create template for a bot.
    @ToolbarContentBuilder private var actions: some ToolbarContent {
        ModalCloseItem("Close details") { dismiss() }
        if let bot {
            ToolbarItem(placement: .topBarTrailing) {
                Button(L10n.tr("Create template"), systemImage: "square.and.arrow.up") { template = EditorRequest(BotDraft(bot)) }
            }
        }
    }

    /// The bot's avatar and name, and what runs it.
    private func identity(_ bot: Bot) -> some View {
        VStack(spacing: Space.s4) {
            LeadAgentAvatar(bot: bot)
                .padding(.bottom, Space.s10)
            Text(bot.name)
                .font(.title3.weight(.semibold))
                .foregroundStyle(Palette.text)
                .multilineTextAlignment(.center)
            HStack(spacing: Space.s6) {
                AgentIcon(registry: model.agentRegistry(bot.backend), size: 13)
                Text(bot.model.map { "\(model.backendName(bot.backend)) · \($0)" } ?? model.backendName(bot.backend))
            }
            .font(.footnote)
            .foregroundStyle(Palette.secondary)
        }
        .frame(maxWidth: .infinity)
        .padding(.top, Space.s40)
    }

    @ViewBuilder private var page: some View {
        switch tab {
        case .details:
            if let bot {
                WorkTimeline(bot: bot, openCard: openCard, openThread: { thread = $0 }, openSettings: {
                    withAnimation(Motion.reduced(Motion.morph, reduceMotion)) { tab = .settings }
                }) {
                    RoutinesView(botId: botId, initialId: routineId)
                    if !bot.devServers.isEmpty { DevServersSection(bot: bot) }
                }
            }
        case .computer:
            BotComputerPage(botId: botId)
        case .library:
            LibraryView(botId: botId, openArtifact: openArtifact)
        case .memory:
            MemoryCard(botId: botId, memory: $memory, section: $memorySection)
        case .settings:
            if let form {
                BotSettingsForm(draft: Bindable(form).draft, error: saveError, scrolls: false, inDetails: true)
            }
        }
    }

    /// Saves a moment after the last change, like the desktop inspector.
    private func autosave() {
        pending?.cancel()
        guard let form else { return }
        let botId = botId
        pending = Task {
            try? await Task.sleep(for: .milliseconds(600))
            guard !Task.isCancelled else { return }
            await saving?.value
            // Only what was edited goes out, on top of the bot as the host has it by now: a draft that missed an agent
            // change must not save the old agent back.
            guard !Task.isCancelled, let live = model.bots[botId], form.draft.isValid, let edits = form.send(over: live) else { return }
            saving = Task {
                do {
                    form.landed(try await model.save(edits.normalized(saved: live)))
                    saveError = nil
                } catch {
                    form.landed(nil)
                    if presence.shown { saveError = error.localizedDescription } else { model.lastError = error.localizedDescription }
                }
            }
        }
    }
}

/// Whether a page is on screen, for work that outlives it.
@MainActor private final class PagePresence {
    var shown = true
}
