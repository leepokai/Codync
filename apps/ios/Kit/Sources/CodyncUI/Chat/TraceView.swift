import CodyncKit
import SwiftUI

/// "Full conversation": everything the agent did — narration, thinking, tool
/// calls with output and diffs, plans — grouped by turn.
public struct TraceView: View {
    let botId: String

    public init(botId: String) { self.botId = botId }
    @Environment(BotStore.self) private var model

    public var body: some View {
        let all = model.chat(botId)
        let turns = Dictionary(grouping: all, by: \.turn)
            .sorted { $0.key < $1.key }
        // The running turn's thoughts start unfolded.
        let running = Entry.runningTurn(all, working: model.bots[botId]?.isWorking(in: botId) == true)
        VStack(spacing: 0) {
            ModalHeader("Full conversation")
            ScrollView {
            LazyVStack(alignment: .leading, spacing: 22) {
                if turns.isEmpty {
                    Text(L10n.tr("Nothing yet.")).foregroundStyle(Palette.tertiary)
                }
                ForEach(turns, id: \.key) { turn, entries in
                    VStack(alignment: .leading, spacing: 8) {
                        // A plain one-line turn header (CardSection's own title wraps).
                        Text(entries.first { $0.kind == "user" }?.data.text ?? L10n.tr("Turn {turn}").replacingOccurrences(of: "{turn}", with: String(turn)))
                            .lineLimit(1)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(Palette.text)
                            .padding(.leading, 4)
                        CardSection {
                            ForEach(Entry.nested(entries), id: \.entry.id) { TraceRow(entry: $0.entry, unfolded: turn == running).nested($0.depth) }
                        }
                    }
                }
            }
            .padding(20)
            .frame(maxWidth: .infinity, alignment: .leading)
            }
            .defaultScrollAnchor(.bottom)
        }
        .background(Palette.background)
        .tracked(.screenViewed(.trace))
    }
}

extension View {
    /// A step a subagent took, indented under the call that launched it. ponytail: one indent for any depth; Claude's
    /// subagents launch none of their own.
    func nested(_ depth: Int) -> some View {
        padding(.leading, depth > 0 ? 24 : 0)
    }
}

/// What a lazy list of trace rows has unfolded, kept outside the rows: a row scrolled away can leave memory without
/// losing the reader's choice when it comes back.
@Observable final class TraceExpansion {
    private var states: [String: Bool] = [:]

    func expanded(_ id: String, unfolded: Bool) -> Bool { states[id] ?? unfolded }

    func set(_ expanded: Bool, for id: String) { states[id] = expanded }
}

struct TraceRow: View {
    let entry: Entry
    let unfolded: Bool
    let expansion: TraceExpansion?
    @State private var ownExpanded: Bool

    /// The running turn's thoughts start unfolded, so its reasoning reads as it comes in.
    init(entry: Entry, unfolded: Bool, expansion: TraceExpansion? = nil) {
        self.entry = entry
        self.unfolded = unfolded
        self.expansion = expansion
        _ownExpanded = State(initialValue: unfolded)
    }

    private var expanded: Binding<Bool> {
        if let expansion {
            Binding(get: { expansion.expanded(entry.id, unfolded: unfolded) }, set: { expansion.set($0, for: entry.id) })
        } else {
            $ownExpanded
        }
    }

    var body: some View {
        let d = entry.data
        switch entry.kind {
        case "user":
            Label { Text(d.text ?? "").foregroundStyle(Palette.text) } icon: { Image(systemName: "person.fill").foregroundStyle(Palette.secondary) }
                .font(.subheadline)
        case "agent":
            VStack(alignment: .leading, spacing: 4) {
                Text(L10n.tr(d.final == true ? "Reply" : "Said")).font(.caption2.bold()).foregroundStyle(Palette.tertiary)
                MarkdownText(d.text ?? "")
            }
        case "thought":
            Disclosure(isExpanded: expanded) {
                Text(d.text ?? "").font(.footnote).foregroundStyle(Palette.secondary).textSelection(.enabled)
            } label: {
                Label { Text(L10n.tr("Thinking")) } icon: {
                    ThinkingOrb(size: 16, color: Palette.secondary, animated: false)
                }.font(.subheadline).foregroundStyle(Palette.secondary)
            }
        case "tool":
            ToolRow(data: d, id: entry.id, expansion: expansion)
        case "plan":
            VStack(alignment: .leading, spacing: 6) {
                Label(L10n.tr("Plan"), systemImage: "checklist").font(.subheadline.bold())
                ForEach(Array((d.entries ?? []).enumerated()), id: \.offset) { _, item in
                    Label {
                        Text(item.content).strikethrough(item.status == "completed").foregroundStyle(Palette.text)
                    } icon: {
                        Image(systemName: item.status == "completed" ? "checkmark.circle.fill" : item.status == "in_progress" ? "circle.dotted" : "circle")
                            .foregroundStyle(item.status == "completed" ? Palette.accent : Palette.tertiary)
                    }
                    .font(.footnote)
                }
            }
        case "permission":
            Label(ToolLabels.title(d) ?? d.title ?? "Approval", systemImage: "hand.raised")
                .font(.subheadline)
                .foregroundStyle(Palette.secondary)
        default:
            Text(L10n.tr(d.text ?? "")).font(.footnote).foregroundStyle(Palette.tertiary)
        }
    }
}

struct ToolRow: View {
    let data: EntryData
    let id: String
    let expansion: TraceExpansion?
    @State private var ownExpanded = false

    init(data: EntryData, id: String, expansion: TraceExpansion? = nil) {
        self.data = data
        self.id = id
        self.expansion = expansion
    }

    private var expanded: Binding<Bool> {
        if let expansion {
            Binding(get: { expansion.expanded(id, unfolded: false) }, set: { expansion.set($0, for: id) })
        } else {
            $ownExpanded
        }
    }

    private var icon: String {
        switch data.toolKind {
        case "read": "doc.text"
        case "edit": "pencil"
        case "delete": "trash"
        case "move": "arrow.right.doc.on.clipboard"
        case "search": "magnifyingglass"
        case "execute": "terminal"
        case "think": "brain"
        case "fetch": "globe"
        default: "wrench.and.screwdriver"
        }
    }

    private var orb: ThinkingOrb.State {
        switch data.toolKind {
        case "search": .searching
        case "fetch": .connecting
        case "edit": .shaping
        default: .working
        }
    }

    private var hasBody: Bool {
        !(data.output ?? "").isEmpty || !(data.diffs ?? []).isEmpty || data.toolParams != nil
    }

    var body: some View {
        if hasBody {
            Disclosure(isExpanded: expanded) {
                VStack(alignment: .leading, spacing: 8) {
                    if let params = data.toolParams { ToolParams(params: params) }
                    ForEach(data.diffs ?? [], id: \.self) { DiffView(diff: $0) }
                    if let out = data.output, !out.isEmpty { CodeBox(text: out) }
                }
            } label: { label }
        } else {
            label
        }
    }

    private var label: some View {
        let title = ToolLabels.title(data) ?? data.title ?? "Tool"
        return HStack(spacing: 8) {
            ToolMark(data: data, fallback: icon, size: 14).frame(width: 18)
            VStack(alignment: .leading, spacing: 2) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(title == "Tool" ? L10n.tr("Tool") : title).font(.subheadline).foregroundStyle(Palette.text).lineLimit(2)
                    // A remote tool's call names the other computer it ran on.
                    if let computer = data.remoteComputer {
                        Text(verbatim: computer).font(.subheadline).foregroundStyle(Palette.tertiary).lineLimit(1)
                    }
                }
                if let line = data.subagent?.line {
                    Text(line).font(.footnote).foregroundStyle(Palette.tertiary).lineLimit(1)
                }
            }
            Spacer(minLength: 4)
            switch data.status {
            case "completed": Image(systemName: "checkmark").foregroundStyle(Palette.accent)
            case "failed": Image(systemName: "xmark").foregroundStyle(Palette.danger)
            default: ThinkingOrb(state: orb, size: 16, color: Palette.secondary)
            }
        }
        .font(.caption)
    }
}
