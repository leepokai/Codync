import CodyncKit
import SwiftUI

/// Every avatar shape in the chosen color, then every color, as wrapping, centered grids
/// (the New bot dialog and the bot's Settings).
struct AvatarPicker: View {
    @Binding var shape: String
    @Binding var color: String

    var body: some View {
        VStack(spacing: Space.s16) {
            WrapLayout(spacing: Space.s6) {
                ForEach(AvatarPalette.shapes, id: \.self) { s in
                    choice(L10n.fill(L10n.tr("{shape} shape"), ["shape": L10n.tr(s)]), chosen: s == shape) { shape = s } label: {
                        CharacterAvatar(shape: s, color: color, size: 40)
                    }
                }
            }
            WrapLayout(spacing: Space.s6) {
                ForEach(AvatarPalette.colors) { c in
                    choice(L10n.tr(c.label), chosen: c.id == color) { color = c.id } label: {
                        Circle().fill(c.color).frame(width: 28, height: 28)
                    }
                }
            }
        }
        .frame(maxWidth: .infinity)
    }

    private func choice(_ title: String, chosen: Bool, pick: @escaping () -> Void, @ViewBuilder label: () -> some View) -> some View {
        Button { withAnimation(Motion.hover) { pick() } } label: { label().choiceRing(chosen) }
            .buttonStyle(.plain)
            .accessibilityLabel(title)
            .accessibilityAddTraits(chosen ? .isSelected : [])
    }
}

extension View {
    /// The accent ring around a chosen shape, color or group member.
    func choiceRing(_ chosen: Bool) -> some View {
        padding(4).background(Circle().strokeBorder(chosen ? Palette.accent : .clear, lineWidth: 2))
    }
}
