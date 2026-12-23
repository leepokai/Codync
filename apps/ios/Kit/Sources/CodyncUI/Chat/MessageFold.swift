import CodyncKit
import SwiftUI

/// A long message in a conversation between bots: folded, its first lines fade out above Show more; unfolded, Show less
/// closes it (desktop `MessageFold`, Android `MessageFold`).
struct MessageFold<Content: View>: View {
    @Binding var expanded: Bool
    @ViewBuilder let content: Content
    @Environment(\.rowWillToggle) private var rowWillToggle

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s4) {
            // Laid out whole, then cut: a height cap alone makes each paragraph give way to one truncated line.
            content
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxHeight: expanded ? nil : Self.foldedHeight, alignment: .top)
                .clipped()
                .mask { fade }
            Button {
                rowWillToggle()
                Motion.animate { expanded.toggle() }
            } label: {
                HStack(spacing: Space.s4) {
                    Text(expanded ? L10n.tr("Show less") : L10n.tr("Show more")).font(.caption.weight(.medium))
                    Image(systemName: expanded ? "chevron.up" : "chevron.down").font(.system(size: 9, weight: .semibold))
                }
                .foregroundStyle(Palette.secondary)
                .padding(.vertical, Space.s4)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
    }

    /// The desktop's folded height.
    private static var foldedHeight: CGFloat { 128 }

    /// Opaque down to the middle, then clear at the bottom edge while folded; opaque throughout once unfolded.
    private var fade: some View {
        LinearGradient(stops: [.init(color: Palette.black, location: 0.5), .init(color: expanded ? Palette.black : .clear, location: 1)],
                       startPoint: .top, endPoint: .bottom)
    }
}
