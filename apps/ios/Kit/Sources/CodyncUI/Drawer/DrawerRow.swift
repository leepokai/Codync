import CodyncKit
import SwiftUI

/// A row of the drawer: a mark, a name with what belongs `beside` it, a line under them only while something goes on, and a
/// dot. The name is heavier in the row of what the page shows (`chosen`) and where something waits for the reader.
struct DrawerRow<Mark: View, Beside: View, Now: View>: View {
    let name: String
    let chosen: Bool
    let dot: NotificationDot?
    @ViewBuilder let mark: Mark
    @ViewBuilder let beside: Beside
    @ViewBuilder let now: Now
    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        HStack(spacing: Space.s12) {
            mark
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: Space.s6) {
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

/// A pinned workflow in the bot list.
public struct PinnedWorkflowRow: View {
    private let workflow: WorkflowSummary

    public init(_ workflow: WorkflowSummary) { self.workflow = workflow }

    public var body: some View {
        DrawerRow(name: workflow.title, chosen: false, dot: workflow.needsYou ? .needsYou : nil) {
            Image("workflow")
                .resizable()
                .frame(width: 19, height: 19)
                .foregroundStyle(Palette.text)
                .frame(width: 34, height: 34)
                .background(Palette.field, in: RoundedRectangle(cornerRadius: Radius.tile(34), style: .continuous))
        } beside: {} now: {
            if let running = workflow.running, let words = WorkflowCopy.status(running) {
                Text(L10n.tr(words)).foregroundStyle(workflow.needsYou ? Palette.attention : Palette.secondary)
            }
        }
    }
}
