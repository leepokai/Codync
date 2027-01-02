import CodyncKit
import SwiftUI

/// What the More tab's search finds on one computer (the store in the environment): its workflows, then the
/// agents, skills and connectors to add. The connectors stand last, since the registry only answers once typing pauses. A
/// row opens what its own list would.
public struct MoreResults: View {
    private let query: String
    private let opened: (AnalyticsEvent.MoreSearch) -> Void
    private let openWorkflow: (WorkflowSummary) -> Void
    @Binding private var closing: AnalyticsEvent
    @Environment(BotStore.self) private var model
    @State private var answers = MoreAnswers()
    /// Counts the taps on Try again.
    @State private var attempt = 0
    @State private var agent: Backend?
    @State private var skill: SkillRef?
    @State private var connector: MarketConnector?

    /// `closing`: what to record if the search is closed now, nothing opened from it. `opened` hears what kind of thing a tap
    /// opened, `openWorkflow` pushes a workflow.
    public init(query: String, closing: Binding<AnalyticsEvent>, opened: @escaping (AnalyticsEvent.MoreSearch) -> Void,
                openWorkflow: @escaping (WorkflowSummary) -> Void) {
        self.query = query
        _closing = closing
        self.opened = opened
        self.openWorkflow = openWorkflow
    }

    public var body: some View {
        let workflows = WorkflowSummary.matching(model.workflows, query)
        let agents = model.marketAgents(matching: query)
        let skills = answers.skills.matching(query)
        let connectors = answers.connectors(for: query)
        let anything = !(workflows.isEmpty && agents.isEmpty && skills.isEmpty && connectors.isEmpty)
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
                section("Connectors", connectors) { item in
                    row(item.title, item.description ?? item.name) {
                        ServiceLogo(website: item.website, name: item.title, registryName: item.name, size: 32)
                    } open: { opened(.connector); connector = item }
                }
                end(anything: anything)
            }
            .padding(.horizontal, Space.s20)
            .padding(.bottom, Space.s16)
        }
        .scrollDismissesKeyboard(.interactively)
        .scrollEdgeEffectStyle(.soft, for: .top)
        .onChange(of: answers.closing(query, found: anything, online: online), initial: true) { closing = $1 }
        .task(id: Ask(online: online, attempt: attempt)) { await answers.loadSkills(fetch: model.marketSkills) }
        .task(id: Ask(words: query, online: online, attempt: attempt)) { await answers.search(query, fetch: model.marketConnectors) }
        .codyncSheet(item: $agent) { AgentSheet(initial: $0) }
        .codyncSheet(item: $skill) { SkillSheet(skill: $0) }
        .codyncSheet(item: $connector) { ConnectorDetailSheet(item: $0, from: .search) {} }
    }

    /// Under the results: what is still asked, what couldn't be answered, the registry's next page, or that there is nothing.
    @ViewBuilder private func end(anything: Bool) -> some View {
        if answers.waits(for: query) {
            Spinner().frame(maxWidth: .infinity).padding(.vertical, Space.s16)
        } else {
            if let error = answers.error {
                HStack(spacing: Space.s8) {
                    Text(L10n.tr(error)).font(.footnote).foregroundStyle(Palette.danger).frame(maxWidth: .infinity, alignment: .leading)
                    IconButton("Try again", systemImage: "arrow.clockwise") { attempt += 1 }
                }
                .padding(.vertical, Space.s8)
            }
            if let cursor = answers.next {
                // A page that fails says so above, with its Try again.
                LoadMoreRow(cursor: cursor, failed: false) { await answers.loadMore(fetch: model.marketConnectors) }
            } else if !anything, answers.error == nil {
                EmptyState(title: "No results", systemImage: "magnifyingglass")
            }
        }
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

/// What the computer is asked again for: other words, a link that came or went, a tap on Try again.
private struct Ask: Hashable {
    var words = ""
    let online: Bool
    let attempt: Int
}
