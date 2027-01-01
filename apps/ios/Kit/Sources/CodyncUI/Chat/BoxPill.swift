import CodyncKit
import SwiftUI

/// A glass pill that stands over a message box: a mark and a word or two, faint while it is off (a menu's label is by itself).
struct BoxPill<Label: View>: View {
    let action: () -> Void
    @ViewBuilder let label: Label
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        Button(action: action) { BoxPillLabel { label }.opacity(isEnabled ? 1 : 0.4) }
            .buttonStyle(PressScale())
            .glass(in: Capsule())
    }
}

/// What such a pill shows, for one that opens a menu: the glass goes around the menu.
struct BoxPillLabel<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        HStack(spacing: Space.s6) { content }
            .font(.subheadline)
            .foregroundStyle(Palette.text)
            .lineLimit(1)
            .frame(minHeight: 36)
            .padding(.horizontal, Space.s12)
            .contentShape(Capsule())
    }
}

/// Pills side by side over a message box; those that don't fit scroll sideways.
struct BoxPillRow<Pills: View>: View {
    @ViewBuilder let pills: Pills

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.s8) { pills }
                .padding(.horizontal, Space.s16)
        }
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        .scrollClipDisabled()
    }
}
