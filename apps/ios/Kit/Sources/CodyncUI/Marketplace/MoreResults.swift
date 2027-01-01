import CodyncKit
import SwiftUI

/// What the More tab's search finds on one computer (the store in the environment): its workflows, then the
/// agents, skills and connectors to add. The connectors stand last, since the registry only answers once typing pauses. A
/// row opens what its own list would.
public struct MoreResults: View {
    private let query: String
    private let opened: (AnalyticsEvent.MoreSearch) -> Void
    private let openWorkflow: (WorkflowSummary) -> Void
    @Binding private var found: Bool
    @Environment(BotStore.self) private var model
    @State private var connectors = ConnectorCatalog<MarketConnector>()
    /// The words the registry answered for: before that, nothing found may only mean it wasn't asked yet.
    @State private var answered: String?
    @State private var skills: [MarketSkill] = []
    @State private var error: String?
    @State private var agent: AgentTarget?
    @State private var skill: SkillRef?
    @State private var connector: MarketConnector?

    /// `found`: whether anything matches. `opened` hears what kind of thing a tap opened, `openWorkflow` pushes a workflow.
    public init(query: String, found: Binding<Bool>, opened: @escaping (AnalyticsEvent.MoreSearch) -> Void,
                openWorkflow: @escaping (WorkflowSummary) -> Void) {
        self.query = query
        _found = found
        self.opened = opened
        self.openWorkflow = openWorkflow
    }

    public var body: some View {
        let workflows = WorkflowSummary.matching(model.workflows, query)
        let agents = model.marketAgents(matching: query)
        let foundSkills = skills.matching(query)
        let anything = !(workflows.isEmpty && agents.isEmpty && foundSkills.isEmpty && connectors.items.isEmpty)
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ListStart()
                section("Workflows", workflows) { workflow in
                    Button { opened(.workflow); openWorkflow(workflow) } label: { WorkflowSummaryLine(workflow: workflow) }
                }
                section("Agents", agents) { backend in
                    row(backend.name, L10n.tr(backend.marketStatus(model.agentSetups.latest(.install, for: backend.id)))) {
                        AgentIcon(registry: backend.registry ?? backend.id, size: 18)
                    } open: { opened(.agent); agent = AgentTarget(backend: backend) }
                }
                section("Skills", foundSkills) { found in
                    row(found.name, found.description) { Image(systemName: "book.pages").font(.system(size: 16)) } open: { opened(.skill); skill = SkillRef(found) }
                }
                section("Connectors", connectors.items.items) { found in
                    row(found.title, found.description ?? found.name) {
                        ServiceLogo(website: found.website, name: found.title, registryName: found.name, size: 32)
                    } open: { opened(.connector); connector = found }
                }
                if answered != query {
                    Spinner().frame(maxWidth: .infinity).padding(.vertical, Space.s16)
                } else if let error = error ?? connectors.error {
                    Text(L10n.tr(error)).font(.footnote).foregroundStyle(Palette.danger).padding(.vertical, Space.s16)
                } else if !anything {
                    EmptyState(title: "No results", systemImage: "magnifyingglass")
                } else if let cursor = connectors.cursor {
                    LoadMoreRow(cursor: cursor, failed: false) { await connectors.loadMore(fetch: fetch) }
                }
            }
            .padding(.horizontal, Space.s20)
            .padding(.bottom, Space.s16)
        }
        .scrollDismissesKeyboard(.interactively)
        .scrollEdgeEffectStyle(.soft, for: .top)
        .onChange(of: anything, initial: true) { found = anything }
        .task {
            do { skills = try await model.marketSkills() } catch { if !Task.isCancelled { self.error = error.localizedDescription } }
        }
        .task(id: query) {
            guard (try? await Task.sleep(for: .milliseconds(300))) != nil else { return }
            await connectors.load(search: query, fetch: fetch)
            if !Task.isCancelled { answered = query }
        }
        .codyncSheet(item: $agent) { AgentSheet(initial: $0.backend, opensInstall: $0.opensInstall) }
        .codyncSheet(item: $skill) { SkillSheet(skill: $0) }
        .codyncSheet(item: $connector) { ConnectorDetailSheet(item: $0, from: .search) {} }
    }

    private func fetch(search: String, cursor: String?) async throws -> (items: [MarketConnector], next: String?) {
        try await model.marketConnectors(search: search, cursor: cursor)
    }

    @ViewBuilder private func section<Item: Identifiable>(_ title: String, _ items: [Item], @ViewBuilder row: @escaping (Item) -> some View) -> some View {
        if !items.isEmpty {
            Text(L10n.tr(title))
                .font(.footnote.weight(.semibold))
                .foregroundStyle(Palette.tertiary)
                .padding(.top, Space.s16)
                .padding(.bottom, Space.s4)
                .accessibilityAddTraits(.isHeader)
            ForEach(items) { row($0).buttonStyle(.plain).padding(.vertical, Space.s8) }
        }
    }

    private func row(_ name: String, _ detail: String, @ViewBuilder icon: () -> some View, open: @escaping () -> Void) -> some View {
        Button(action: open) {
            HStack(spacing: Space.s12) {
                icon()
                    .frame(width: 32, height: 32)
                    .background(Palette.surface, in: RoundedRectangle(cornerRadius: Radius.tile(32), style: .continuous))
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: Space.s2) {
                    Text(name).font(.body.weight(.medium)).foregroundStyle(Palette.text)
                    Text(detail).font(.footnote).foregroundStyle(Palette.secondary)
                }
                .lineLimit(1)
                Spacer(minLength: 0)
            }
            .contentShape(Rectangle())
        }
    }
}
