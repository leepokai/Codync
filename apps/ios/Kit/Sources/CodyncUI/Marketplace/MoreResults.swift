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
    @State private var answers = MoreAnswers()
    @State private var agent: Backend?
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
        let skills = answers.skills.matching(query)
        let connectors = answers.connectors
        let anything = !(workflows.isEmpty && agents.isEmpty && skills.isEmpty && connectors.items.isEmpty)
        let online = model.connection == .online
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ListStart()
                section("Workflows", workflows) { workflow in
                    Button { opened(.workflow); openWorkflow(workflow) } label: { WorkflowSummaryLine(workflow: workflow) }
                }
                section("Agents", agents) { backend in
                    row(backend.name, L10n.tr(backend.marketStatus(model.agentSetups.latest(.install, for: backend.id)))) {
                        AgentIcon(registry: backend.registry ?? backend.id, size: 18)
                    } open: { opened(.agent); agent = backend }
                }
                section("Skills", skills) { item in
                    row(item.name, item.description) { Image(systemName: "book.pages").font(.system(size: 16)) } open: { opened(.skill); skill = SkillRef(item) }
                }
                section("Connectors", connectors.items.items) { item in
                    row(item.title, item.description ?? item.name) {
                        ServiceLogo(website: item.website, name: item.title, registryName: item.name, size: 32)
                    } open: { opened(.connector); connector = item }
                }
                if answers.waits(for: query) {
                    Spinner().frame(maxWidth: .infinity).padding(.vertical, Space.s16)
                } else if let error = answers.error {
                    Text(L10n.tr(error)).font(.footnote).foregroundStyle(Palette.danger).padding(.vertical, Space.s16)
                } else if !anything {
                    EmptyState(title: "No results", systemImage: "magnifyingglass")
                } else if let cursor = connectors.cursor {
                    LoadMoreRow(cursor: cursor, failed: false) { await connectors.loadMore(fetch: model.marketConnectors) }
                }
            }
            .padding(.horizontal, Space.s20)
            .padding(.bottom, Space.s16)
        }
        .scrollDismissesKeyboard(.interactively)
        .scrollEdgeEffectStyle(.soft, for: .top)
        .onChange(of: anything, initial: true) { found = anything }
        .task(id: online) { await answers.loadSkills(fetch: model.marketSkills) }
        .task(id: [query, online ? "online" : "waiting"]) { await answers.search(query, online: online, fetch: model.marketConnectors) }
        .codyncSheet(item: $agent) { AgentSheet(initial: $0) }
        .codyncSheet(item: $skill) { SkillSheet(skill: $0) }
        .codyncSheet(item: $connector) { ConnectorDetailSheet(item: $0, from: .search) {} }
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
