import CodyncKit
import SwiftUI

/// Extensions for the bots on one computer (the store in the environment): Agents, Login
/// profiles, Connectors and Skills, one at a time. Each list scrolls; the connectors load more from the
/// registry as their end comes into view (`ConnectorCatalog`). Installing happens on that
/// computer; each bot turns connectors and skills on in its settings.
public struct MarketplaceView: View {
    @Environment(BotStore.self) var model
    @State var search = ""
    @State var connectors = ConnectorCatalog<MarketConnector>()
    @State var skills: [MarketSkill] = []
    @State var loadingSkills = true
    @State var error: String?
    @State var viewingConnector: MarketConnector?
    @State var busySkill: String?
    @State var addingConnector = false
    @State var writingSkill = false
    @State var viewingSkill: SkillRef?
    @State var agent: AgentTarget?
    @State var addingNode = false
    @State var section = ExtensionSection.agents
    @State var showInstalled = false
    @State var showCredentials = false
    /// Disabled and not installed agents stay hidden until the explicit switch reveals them, including during search.
    @State var showDisabled = false
    /// Bumped when a pin changes, so the lists redraw (pins live in `UserDefaults`, like pinned workflows).
    @State var pinRevision = 0
    @Environment(\.dismissModal) private var dismiss
    @Environment(\.horizontalSizeClass) var sizeClass

    /// Each computer has its own marketplace (the `BotStore` in the environment).
    public init() {}

    var query: String { search.trimmingCharacters(in: .whitespaces) }

    var allAgents: [Backend] {
        (model.hello?.backends ?? []).filter { $0.available || $0.installed == true || $0.curated == true }
    }

    /// How many agents the default list hides on this computer (the Show switch shows while there are any).
    var disabledCount: Int { allAgents.filter { !($0.installed == true && $0.isEnabled) }.count }

    var agents: [Backend] {
        Backend.visibleMarketplaceAgents(allAgents, query: query, showHidden: showDisabled)
    }

    /// This device's pinned agent ids, most recently pinned first.
    var pinnedIds: [String] {
        let _ = pinRevision
        return PinnedAgents.ids(model.computer.id)
    }

    func togglePin(_ backend: Backend) {
        PinnedAgents.toggle(backend.id, computer: model.computer.id)
        pinRevision += 1
    }

    var shownSkills: [MarketSkill] {
        query.isEmpty ? skills : skills.filter { $0.name.localizedCaseInsensitiveContains(query) || $0.description.localizedCaseInsensitiveContains(query) }
    }

    private var installedCount: Int { model.installedConnectors.count + model.installedSkills.count }

    public var body: some View {
        ZStack {
            if showInstalled {
                InstalledView { withAnimation(Motion.layout) { showInstalled = false } }
                    .transition(.move(edge: .trailing).combined(with: .opacity))
            } else {
                page.transition(.move(edge: .leading).combined(with: .opacity))
            }
        }
        .background(Palette.background)
        .tracked(.screenViewed(.marketplace))
        .task {
            // Waits for the computer, so a catalog row's Added doesn't read an empty list.
            _ = try? await model.ready()
            await model.refreshPlugins()
        }
        // Picks up CLIs installed or signed in outside Codync.
        .task { await model.refreshBackends() }
        .task { await loadConnectors() }
        .task {
            loadingSkills = true
            do { skills = try await model.marketSkills() } catch { report(error) }
            if !Task.isCancelled { loadingSkills = false }
        }
        .codyncSheet(item: $viewingConnector) { item in
            ConnectorDetailSheet(item: item, from: .extensions) { Task { await loadConnectors() } }
        }
        .codyncSheet(isPresented: $showCredentials) { CredentialsView() }
        .codyncSheet(isPresented: $addingConnector) { CustomConnectorSheet() }
        .codyncSheet(item: $viewingSkill) { SkillSheet(skill: $0) }
        .codyncSheet(isPresented: $writingSkill) { NewSkillSheet() }
        .codyncSheet(item: $agent) { AgentSheet(initial: $0.backend, opensInstall: $0.opensInstall) }
        .codyncSheet(isPresented: $addingNode) { InstallSheet(backend: nil, step: .node) { addingNode = false } }
    }

    private var page: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.s32) {
                header
                searchField
                if sizeClass == .compact {
                    VStack(alignment: .leading, spacing: Space.s8) {
                        TabChoice(selection: $section, options: ExtensionSection.allCases.map { (id: $0, label: $0.title) })
                        sourceLine
                    }
                    tabBody
                } else {
                    HStack(alignment: .top, spacing: Space.s20) {
                        extensionRail
                        VStack(alignment: .leading, spacing: Space.s12) {
                            sourceLine
                            tabBody.frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }
                }
                if let error = error ?? connectors.error {
                    Text(L10n.tr(error)).font(.footnote).foregroundStyle(Palette.danger)
                }
            }
            .padding(.horizontal, sizeClass == .compact ? Space.s20 : Space.s32)
            .padding(.vertical, Space.s20)
            .frame(maxWidth: 980)
            .frame(maxWidth: .infinity)
        }
        .background(Palette.background)
        // dismissModal slides the sheet away; clearing the binding would cut it off.
        .toolbar {
            ModalCloseItem { dismiss() }
        }
        .showsSystemBar()
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: Space.s16) {
            // Everything here lives on one computer; say which.
            HStack(spacing: Space.s10) {
                ComputerBadge(model.computer, size: 32)
                VStack(alignment: .leading, spacing: 0) {
                    Text(L10n.tr("Extensions"))
                        .font(.title2.weight(.semibold))
                        .foregroundStyle(Palette.text)
                    Text(model.hostName)
                        .font(.subheadline)
                        .foregroundStyle(Palette.secondary)
                }
                .lineLimit(1)
                .minimumScaleFactor(0.7)
                Spacer(minLength: Space.s8)
                // Beside the title, in the room left of Close, so the list can fill the screen.
                Button { withAnimation(Motion.layout) { showCredentials = true } } label: {
                    Label(L10n.tr("Credentials"), systemImage: "lock.shield")
                }
                .buttonStyle(SecondaryButtonStyle())
                .fixedSize()
                .layoutPriority(1)
            }
            .frame(maxWidth: .infinity)
            if installedCount > 0 {
                Button { withAnimation(Motion.layout) { showInstalled = true } } label: {
                    HStack(spacing: Space.s8) {
                        HStack(spacing: -Space.s8) {
                            ForEach(Array(model.installedConnectors.prefix(3))) { c in
                                ServiceLogo(website: nil, name: c.name, registryName: c.registryName, size: 26)
                            }
                            ForEach(Array(model.installedSkills.prefix(max(0, 3 - min(3, model.installedConnectors.count))))) { _ in
                                SkillGlyph()
                                    .frame(width: 26, height: 26)
                            }
                        }
                        VStack(alignment: .leading, spacing: Space.s2) {
                            Text(L10n.tr("{count} installed").replacingOccurrences(of: "{count}", with: String(installedCount)))
                            Text(L10n.tr("Connectors & skills")).font(.caption)
                        }
                        .foregroundStyle(Palette.secondary)
                        Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
        }
        .padding(.top, Space.s32)
    }

    /// One sentence for the open section, tucked under its tab.
    private var sourceLine: some View {
        Text(L10n.tr(section.source).replacingOccurrences(of: "{name}", with: model.hostName))
            .font(.footnote)
            .foregroundStyle(Palette.tertiary)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var searchField: some View {
        HStack(spacing: Space.s10) {
            Image(systemName: "magnifyingglass").foregroundStyle(Palette.secondary)
            TextField(L10n.tr("Search agents, connectors and skills"), text: $search)
                .textFieldStyle(.plain)
                .plainTextInput()
                .onSubmit { Task { await loadConnectors() } }
            if !search.isEmpty {
                Button { search = ""; Task { await loadConnectors() } } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(Palette.tertiary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel(L10n.tr("Clear search"))
            }
        }
        .padding(.horizontal, Space.s14)
        .frame(height: 38)
        .background(Palette.bubbleAgent, in: Capsule())
    }

    func agentCard(_ b: Backend) -> some View {
        AgentCard(backend: b, pinned: pinnedIds.contains(b.id), onPin: { togglePin(b) }) { agent = AgentTarget(backend: b) }
    }

    private func loadConnectors() async {
        await connectors.load(search: query, fetch: fetchConnectors)
    }

    func loadMoreConnectors() async {
        await connectors.loadMore(fetch: fetchConnectors)
    }

    private func fetchConnectors(search: String, cursor: String?) async throws -> (items: [MarketConnector], next: String?) {
        try await model.marketConnectors(search: search, cursor: cursor)
    }

    /// A load that SwiftUI cancelled is the next load starting, not a failure to show.
    func report(_ error: Error) {
        if error is CancellationError || Task.isCancelled { return }
        self.error = error.localizedDescription
    }
}

enum ExtensionSection: String, CaseIterable, Identifiable {
    case agents, logins, connectors, skills
    var id: String { rawValue }
    var title: String {
        switch self {
        case .agents: "Agents"
        case .logins: "Login profiles"
        case .connectors: "Connectors"
        case .skills: "Skills"
        }
    }
    var icon: String {
        switch self {
        case .agents: "terminal"
        case .logins: "person.2"
        case .connectors: "point.3.connected.trianglepath.dotted"
        case .skills: "book.pages"
        }
    }
    var source: String {
        switch self {
        case .agents: "Agents come from the ACP registry and install on {name}."
        case .logins: "Each agent runs on the login {name} already has, or on a login profile of its own: another account or an API key."
        case .connectors: "Connectors come from the official MCP Registry and install on {name}."
        case .skills: "Skills come from Anthropic and install on {name}."
        }
    }
}

/// The agent sheet Extensions shows; `opensInstall`: on its install's progress (a notice).
struct AgentTarget: Identifiable {
    let backend: Backend
    var opensInstall = false
    var id: String { backend.id }
}
