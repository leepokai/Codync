import CodyncKit
import SwiftUI

/// One quiet centered line that stands for the rows it opens in place.
struct FoldLine<Rows: View>: View {
    let label: String
    /// Counts an opening.
    let opened: AnalyticsEvent
    @ViewBuilder let rows: Rows
    @Environment(\.rowWillToggle) private var rowWillToggle
    @State private var expanded = false

    var body: some View {
        VStack(spacing: Space.s4) {
            Button(action: toggle) {
                HStack(spacing: Space.s6) {
                    Text(label).foregroundStyle(Palette.secondary)
                    Image(systemName: "chevron.right")
                        .font(.caption2)
                        .foregroundStyle(Palette.tertiary)
                        .rotationEffect(.degrees(expanded ? 90 : 0))
                        .accessibilityHidden(true)
                }
                .font(.footnote)
                .padding(.horizontal, Space.s10)
                .padding(.vertical, Space.s6)
                .contentShape(.rect)
            }
            .buttonStyle(PressScale())
            .accessibilityValue(L10n.tr(expanded ? "Expanded" : "Collapsed"))
            if expanded {
                VStack(spacing: Space.s4) { rows }.transition(.opacity)
            }
        }
        .frame(maxWidth: .infinity)
    }

    private func toggle() {
        if !expanded { Analytics.shared.capture(opened) }
        rowWillToggle()
        Motion.animate { expanded.toggle() }
    }
}
