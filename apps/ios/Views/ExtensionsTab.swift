import CodyncKit
import CodyncUI
import SwiftUI

/// A page pushed over the More tab's cards.
enum ExtensionsPage: Hashable {
    case workflows
    /// One workflow: at a run, or at a step run on its own, when a link or an alert names one. Each of those opened has a
    /// `link` of its own, so the same one opened again leads there again.
    case workflow(String, runId: String? = nil, stepId: String? = nil, link: UUID? = nil)
    case browser
    case browserSession(BotReference)
    case network
    case marketplace
}

/// The More tab: a card for each thing a computer has beside its bots, opening its page over the cards. Workflows,
/// Network and Extensions (its agents, connectors and skills) are one computer's, picked at the top right for all three;
/// Browser lists every computer's. The box at the bottom searches that computer's workflows, agents, connectors and skills,
/// in place of the cards.
struct ExtensionsTab: View {
    /// The highest dot of the bots the Bots tab doesn't show.
    let others: NotificationDot?
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @State private var query = ""
    @FocusState private var typing: Bool
    /// What closing the search now would record, and whether a result was opened from it.
    @State private var closing = AnalyticsEvent.moreSearched(.nothing)
    @State private var opened = false

    var body: some View {
        NavigationStack(path: Bindable(app).extensions) {
            onComputer("More", named: accounts.computers.count > 1) {
                // One view for both: a box put on each of them would be another box, without the keyboard.
                ZStack {
                    if words.isEmpty {
                        ExtensionCards { app.extensions = [$0] }
                    } else {
                        MoreResults(query: words, closing: $closing, opened: opened(from:)) { app.extensions = [.workflow($0.id)] }
                    }
                }
                .returnsToStart(app.toStart[.more, default: 0])
            }
            .overTabRow {
                // Without a computer there is nothing to search.
                if app.extensionsStore != nil {
                    SearchBox(text: $query, typing: $typing, close: closeSearch).padding(.horizontal, Space.s16).padding(.bottom, Space.s8)
                }
            }
            .toolbar { ToolbarItem(placement: .topBarLeading) { BotListButton(others: others) } }
            .navigationDestination(for: ExtensionsPage.self) { page in
                // A link to the workflow already open is another page, which starts afresh.
                destination(page).overTabRow().id(page)
            }
            .onChange(of: app.extensions.first) {
                // A link's page has the cards under it, not a search left open there: only a result's own leads back to its search.
                switch $1 {
                case nil, .workflow: break
                default: closeSearch()
                }
            }
        }
    }

    private var words: String { query.trimmingCharacters(in: .whitespaces) }

    private func opened(from search: AnalyticsEvent.MoreSearch) {
        opened = true
        typing = false
        Analytics.shared.capture(.moreSearched(search))
    }

    private func closeSearch() {
        if !words.isEmpty, !opened { Analytics.shared.capture(closing) }
        query = ""
        opened = false
        typing = false
    }

    @ViewBuilder private func destination(_ page: ExtensionsPage) -> some View {
        switch page {
        case .workflows: onComputer("Workflows") { WorkflowsView { app.extensions.append(.workflow($0.id)) } }
        case let .workflow(id, runId, stepId, _):
            if let store = app.extensionsStore {
                WorkflowDetailView(workflowId: id, pendingRunId: runId, pendingStepId: stepId).environment(store)
            }
        case .browser:
            BrowserManager { app.extensions.append(.browserSession($0)) }
                .listTitle(L10n.tr("Browser"), over: .words(accounts.connectionSummary(hidden: "")))
        case let .browserSession(place): BrowserSessionView(place)
        case .network: onComputer("Network") { NetworkPage() }
        case .marketplace: onComputer("Extensions") { MarketplaceView() }
        }
    }

    /// A page about the tab's computer: its title over that computer's name, and the menu that picks another.
    private func onComputer(_ title: String, named: Bool = true, @ViewBuilder page: () -> some View) -> some View {
        let store = app.extensionsStore
        return Group {
            if let store {
                page().environment(store).id(store.computer.id)
            } else {
                EmptyState(title: "No computer yet", systemImage: "circle.grid.2x2")
            }
        }
        .background(Palette.background)
        .listTitle(L10n.tr(title), over: .name(named ? store?.hostName ?? "" : ""))
        .toolbar {
            if let store, accounts.computers.count > 1 {
                ToolbarItem(placement: .topBarTrailing) {
                    ComputerPicker(shown: store.computer, waits: \.runWaits) { app.extensionsComputer = $0 }
                }
            }
        }
    }
}

/// The cards: a name, one line that says what would make somebody open it, and its icon.
private struct ExtensionCards: View {
    let open: (ExtensionsPage) -> Void
    @Environment(AppStore.self) private var app
    @Environment(BotStore.self) private var store
    @Environment(AccountStore.self) private var accounts
    @Environment(\.horizontalSizeClass) private var width
    @Environment(\.dynamicTypeSize) private var textSize
    /// Asked the computer once: until then a count of none may only mean it isn't known.
    @State private var loaded = false

    var body: some View {
        let online = store.connection == .online
        let columns = width == .regular ? 4 : textSize.isAccessibilitySize ? 1 : 2
        ScrollView {
            VStack(spacing: 0) {
                ListStart()
                LazyVGrid(columns: Array(repeating: GridItem(spacing: Space.s12), count: columns), spacing: Space.s12) {
                    card("Workflows", .workflows, line(.workflows(store.workflows), known: !store.workflows.isEmpty)) {
                        Image("workflow").resizable().frame(width: 28, height: 28)
                    }
                    card("Browser", .browser, .browsers(openBrowsers)) { Image(systemName: "globe").font(.system(size: 27)) }
                    card("Network", .network, line(.network(store.network), known: store.network != nil)) {
                        Image.codyncNetwork.resizable().frame(width: 30, height: 30)
                    }
                    card("Extensions", .marketplace, line(.marketplace(installed: installed), known: installed > 0)) {
                        Image(systemName: "square.grid.2x2").font(.system(size: 27))
                    }
                }
                .padding(Space.s16)
            }
        }
        .scrollEdgeEffectStyle(.soft, for: .top)
        .task(id: online) {
            guard online else { return }
            async let network: Void = store.refreshNetwork()
            async let installed: Void = store.refreshPlugins()
            _ = await (network, installed)
            if !Task.isCancelled { loaded = true }
        }
    }

    private var installed: Int { store.installedConnectors.count + store.installedSkills.count }

    private var openBrowsers: [BrowserState.Open] {
        accounts.computers.compactMap { accounts.store(for: $0.id) }.filter { $0.shownConnection == .online }
            .flatMap { $0.hello?.browser?.open ?? [] }
    }

    /// What a card of this computer says: why it can't be reached, or nothing until the computer answered.
    private func line(_ line: ExtensionLine, known: Bool) -> ExtensionLine {
        guard store.connection == .online else { return ExtensionLine(L10n.tr(store.statusText)) }
        return known || loaded ? line : ExtensionLine("")
    }

    private func card(_ title: String, _ page: ExtensionsPage, _ line: ExtensionLine, @ViewBuilder icon: () -> some View) -> some View {
        Button { open(page) } label: {
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(L10n.tr(title)).font(.body.weight(.semibold)).foregroundStyle(Palette.text)
                Text(line.text).font(.footnote).foregroundStyle(line.needsYou ? Palette.attention : Palette.secondary)
                Spacer(minLength: Space.s8)
                icon().foregroundStyle(Palette.text).accessibilityHidden(true)
            }
            .multilineTextAlignment(.leading)
            .padding(Space.s16)
            .frame(maxWidth: .infinity, minHeight: 132, alignment: .leading)
            .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.xl, style: .continuous))
            .overlay(alignment: .topTrailing) {
                if line.needsYou { NotificationDotView(.needsYou).padding(Space.s16).accessibilityHidden(true) }
            }
        }
        .buttonStyle(PressScale())
        // A card's page has the card's name, so flows find a card by its id.
        .accessibilityIdentifier("card-\(title.lowercased())")
    }
}
