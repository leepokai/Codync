import CodyncKit
import SwiftUI

extension View {
    /// A step a subagent took, indented under the call that launched it. ponytail: one indent for any depth; Claude's
    /// subagents launch none of their own.
    func nested(_ depth: Int) -> some View {
        padding(.leading, depth > 0 ? 24 : 0)
    }
}

/// One step of the running turn, under the working indicator: thinking (unfolded, so its reasoning reads as it comes
/// in), narration, a tool call or a plan (`Entry.isWorkingStep`).
struct StepRow: View {
    let entry: Entry
    @State private var expanded = true

    var body: some View {
        let d = entry.data
        switch entry.kind {
        case "agent":
            VStack(alignment: .leading, spacing: Space.s4) {
                Text(L10n.tr("Said")).font(.caption2.bold()).foregroundStyle(Palette.tertiary)
                MarkdownText(d.text ?? "").copyActions(d.text ?? "")
            }
        case "thought":
            Disclosure(isExpanded: $expanded) {
                Text(d.text ?? "").font(.footnote).foregroundStyle(Palette.secondary).copyActions(d.text ?? "")
            } label: {
                Label { Text(L10n.tr("Thinking")) } icon: {
                    ThinkingOrb(size: 16, color: Palette.secondary, animated: false)
                }.font(.subheadline).foregroundStyle(Palette.secondary)
            }
        case "tool":
            ToolRow(data: d)
        case "plan":
            VStack(alignment: .leading, spacing: Space.s6) {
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
        default:
            EmptyView()
        }
    }
}

/// A tool call: its kind's symbol, title and outcome; parameters, diffs and output unfold.
private struct ToolRow: View {
    let data: EntryData
    @State private var expanded = false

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
            Disclosure(isExpanded: $expanded) {
                VStack(alignment: .leading, spacing: Space.s8) {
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
        return HStack(spacing: Space.s8) {
            ToolMark(data: data, fallback: icon, size: 14).frame(width: 18)
            VStack(alignment: .leading, spacing: Space.s2) {
                HStack(alignment: .firstTextBaseline, spacing: Space.s6) {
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
            Spacer(minLength: Space.s4)
            switch data.status {
            case "completed": Image(systemName: "checkmark").foregroundStyle(Palette.accent)
            case "failed": Image(systemName: "xmark").foregroundStyle(Palette.danger)
            default: ThinkingOrb(state: orb, size: 16, color: Palette.secondary)
            }
        }
        .font(.caption)
    }
}
