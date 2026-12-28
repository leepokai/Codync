import CodyncKit
import SwiftUI

/// One quiet line that stands for the rows it opens in place: centered, or at the left edge (`leading`):
/// under the message it belongs to, among what the agent did.
struct FoldLine<Rows: View>: View {
    let label: String
    /// Counts an opening.
    let opened: AnalyticsEvent
    var leading = false
    var expandedLabel: String?
    @ViewBuilder let rows: Rows
    @Environment(\.rowWillToggle) private var rowWillToggle
    @State private var expanded = false

    var body: some View {
        VStack(alignment: leading ? .leading : .center, spacing: 0) {
            Button(action: toggle) {
                HStack(spacing: Space.s6) {
                    Text(expanded ? expandedLabel ?? label : label).foregroundStyle(Palette.secondary)
                    Image(systemName: "chevron.right")
                        .font(.caption2)
                        .foregroundStyle(Palette.tertiary)
                        .rotationEffect(.degrees(expanded ? 90 : 0))
                        .accessibilityHidden(true)
                }
                .font(.footnote)
                .padding(leading ? .trailing : .horizontal, Space.s10)
                .frame(minHeight: 44)
                .contentShape(.rect)
            }
            .buttonStyle(PressScale())
            .accessibilityValue(L10n.tr(expanded ? "Expanded" : "Collapsed"))
            if expanded {
                VStack(alignment: leading ? .leading : .center, spacing: leading ? Space.s10 : Space.s4) { rows }.transition(.opacity)
            }
        }
        .frame(maxWidth: .infinity, alignment: leading ? .leading : .center)
    }

    private func toggle() {
        if !expanded { Analytics.shared.capture(opened) }
        rowWillToggle()
        Motion.animate { expanded.toggle() }
    }
}
