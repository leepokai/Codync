import CodyncKit
import SwiftUI

/// The size of the mark at the start of a drawer's row: the same in each, so that their names line up.
let drawerMark: CGFloat = 34

/// A row of the drawer: a mark, a name with what belongs `beside` it, what there is to know `now` under them, and a dot. The
/// name is heavier in the row of what the page shows (`chosen`) and where something waits for the reader.
struct DrawerRow<Mark: View, Beside: View, Now: View>: View {
    let name: String
    let chosen: Bool
    var pinned = false
    let dot: NotificationDot?
    /// It opens a page over the list: an arrow at its end.
    var opensPage = false
    @ViewBuilder let mark: Mark
    @ViewBuilder let beside: Beside
    @ViewBuilder let now: Now
    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        HStack(spacing: Space.s12) {
            mark
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: Space.s6) {
                    if pinned { Image(systemName: "pin.fill").font(.caption2).foregroundStyle(Palette.tertiary) }
                    Text(name)
                        .font(.body.weight(chosen || dot != nil ? .semibold : .regular))
                        .foregroundStyle(Palette.text)
                    beside
                }
                now.font(.footnote).foregroundStyle(Palette.secondary)
            }
            .lineLimit(textSize.isAccessibilitySize ? nil : 1)
            .frame(maxWidth: .infinity, alignment: .leading)
            if let dot { NotificationDotView(dot) }
            if opensPage { Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary) }
        }
        .padding(.horizontal, Space.s12)
        .padding(.vertical, Space.s6)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}

public extension View {
    /// A row whose computer is out of reach is faint: what it says was last known before.
    func faint(_ away: Bool) -> some View { opacity(away ? 0.45 : 1) }
}

/// A pinned workflow in the bot list: where it runs, its id and how its last run went.
public struct PinnedWorkflowRow: View {
    private let workflow: WorkflowSummary

    public init(_ workflow: WorkflowSummary) { self.workflow = workflow }

    public var body: some View {
        DrawerRow(name: workflow.title, chosen: false, dot: workflow.needsYou ? .needsYou : nil, opensPage: true) {
            Image("workflow")
                .resizable()
                .frame(width: 19, height: 19)
                .foregroundStyle(Palette.text)
                .frame(width: drawerMark, height: drawerMark)
                .background(Palette.field, in: RoundedRectangle(cornerRadius: Radius.tile(drawerMark), style: .continuous))
        } beside: {} now: {
            // Cut in the middle: the id tells two of the same name apart.
            place.truncationMode(.middle)
            // The dot says it already while it needs the user: VoiceOver reads it once.
            WorkflowOutcome(workflow: workflow).accessibilityHidden(workflow.needsYou)
        }
    }

    private var place: Text {
        let id = Text(verbatim: String(workflow.id.prefix(8))).font(.footnote.monospaced()).foregroundStyle(Palette.tertiary)
        guard let location = workflow.location else { return id }
        return Text("\(location.project ?? L10n.tr("This computer")) · \(id)")
    }
}
