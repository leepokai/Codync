import CodyncKit
import SwiftUI

/// One computer's workflows, a page of the More tab. Open runs come first; the rest follow `updatedAt`. Search
/// finds the ones whose title holds the words or whose id starts with them; `open` pushes one's own page.
public struct WorkflowsView: View {
    private let open: (WorkflowSummary) -> Void

    @Environment(BotStore.self) private var model
    @State private var searching = false
    @State private var query = ""
    @State private var error: String?
    @State private var loaded = false

    public init(open: @escaping (WorkflowSummary) -> Void) { self.open = open }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.s12) {
                if let error {
                    Text(L10n.tr(error)).font(.caption).foregroundStyle(Palette.danger).textSelection(.enabled)
                }
                if model.workflows.isEmpty {
                    Text(L10n.tr(loaded ? "No workflows yet" : "Loading"))
                        .font(.callout)
                        .foregroundStyle(Palette.secondary)
                        .padding(.top, Space.s8)
                } else if shown.isEmpty {
                    Text(L10n.tr("No results"))
                        .font(.callout)
                        .foregroundStyle(Palette.secondary)
                        .padding(.top, Space.s8)
                } else {
                    CardSection(footer: "Hold a workflow to pin it on the bot list.") {
                        ForEach(shown) { workflow in
                            row(workflow)
                        }
                    }
                }
            }
            .padding(Space.s20)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Palette.background)
        // The Bots tab's top edge: the list fades softly under the bar.
        .scrollEdgeEffectStyle(.soft, for: .top)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button(L10n.tr("Search"), systemImage: "magnifyingglass") { searching = true }
            }
        }
        .modifier(ListSearch(searching: $searching, query: $query, prompt: "Search"))
        .task {
            error = await model.reloadWorkflows()
            loaded = true
        }
        .tracked(.screenViewed(.workflows))
    }

    private var shown: [WorkflowSummary] { WorkflowSummary.matching(model.workflows, query) }

    private func row(_ workflow: WorkflowSummary) -> some View {
        Button { open(workflow) } label: {
            WorkflowSummaryLine(workflow: workflow, onCard: true)
        }
        .buttonStyle(.plain)
        .contextActions { workflow.id.hasPrefix("claude:") ? [] : [pinItem(workflow)] }
    }

    private func pinItem(_ workflow: WorkflowSummary) -> MenuItem {
        let _ = PinnedWorkflows.revision
        let pinned = PinnedWorkflows.contains(workflow.id, computer: model.computer.id)
        return MenuItem(pinned ? "Unpin" : "Pin", icon: pinned ? "pin.slash" : "pin") {
            PinnedWorkflows.toggle(workflow.id, computer: model.computer.id)
        }
    }
}

public struct WorkflowSummaryLine: View {
    let workflow: WorkflowSummary
    /// The workflows list draws this on a filled card, so the icon sits on the page color.
    var onCard: Bool = false

    public init(workflow: WorkflowSummary, onCard: Bool = false) {
        self.workflow = workflow
        self.onCard = onCard
    }

    public var body: some View {
        HStack(spacing: Space.s12) {
            Image("workflow")
                .resizable()
                .frame(width: 18, height: 18)
                .foregroundStyle(Palette.text)
                .frame(width: 32, height: 32)
                .background(onCard ? Palette.background : Palette.surface, in: RoundedRectangle(cornerRadius: Radius.tile(32), style: .continuous))
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(workflow.title).font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(1)
                if let location = workflow.location {
                    Text(location.project ?? L10n.tr("This computer")).font(.caption).foregroundStyle(Palette.secondary).lineLimit(1)
                }
                WorkflowIdLine(id: workflow.id)
                WorkflowOutcome(workflow: workflow).font(.caption).lineLimit(1)
            }
            Spacer(minLength: Space.s8)
            Image(systemName: "chevron.right")
                .font(.caption.weight(.semibold))
                .foregroundStyle(Palette.tertiary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }
}

/// How a workflow's run stands, or how its last one went and when.
struct WorkflowOutcome: View {
    let workflow: WorkflowSummary

    var body: some View { Text(words).foregroundStyle(color) }

    private var words: String {
        guard let status = WorkflowCopy.status(workflow.running ?? workflow.lastRun?.status) else {
            return L10n.tr("Never run")
        }
        let label = L10n.tr(status)
        guard workflow.running == nil, let ended = workflow.lastRun?.endedAt else { return label }
        let date = AppFormat.date(Date(milliseconds: ended))
        return "\(label) · \(date)"
    }

    private var color: Color {
        switch workflow.running ?? workflow.lastRun?.status {
        case "failed": Palette.danger
        case "approval": Palette.attention
        default: Palette.secondary
        }
    }
}

/// The workflow's own id, so two workflows with the same name stay distinct.
struct WorkflowIdLine: View {
    let id: String

    var body: some View {
        Text(String(id.prefix(8)))
            .font(.caption.monospaced())
            .foregroundStyle(Palette.tertiary)
            .lineLimit(1)
            .truncationMode(.middle)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Pins live on this phone only, under `pinnedWorkflows.{computerId}`, at most 20.
@MainActor public enum PinnedWorkflows {
    public static let limit = 20
    /// Goes up with each change, whichever page made it: a view that shows the pins reads it.
    public static var revision: Int { changes.count }
    private static let changes = Changes()

    @MainActor @Observable fileprivate final class Changes { var count = 0 }

    public static func key(_ computer: ComputerID) -> String { "pinnedWorkflows.\(computer)" }

    public static func ids(_ computer: ComputerID, defaults: UserDefaults = .standard) -> [String] {
        defaults.stringArray(forKey: key(computer)) ?? []
    }

    public static func contains(_ id: String, computer: ComputerID, defaults: UserDefaults = .standard) -> Bool {
        ids(computer, defaults: defaults).contains(id)
    }

    public static func toggle(_ id: String, computer: ComputerID, defaults: UserDefaults = .standard) {
        var next = ids(computer, defaults: defaults).filter { $0 != id }
        if !contains(id, computer: computer, defaults: defaults) {
            next.insert(id, at: 0)
            if next.count > limit { next = Array(next.prefix(limit)) }
        }
        defaults.set(next, forKey: key(computer))
        changes.count += 1
    }

    public static func remove(_ id: String, computer: ComputerID, defaults: UserDefaults = .standard) {
        let next = ids(computer, defaults: defaults).filter { $0 != id }
        defaults.set(next, forKey: key(computer))
        changes.count += 1
    }
}
