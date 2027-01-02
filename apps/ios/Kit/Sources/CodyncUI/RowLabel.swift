import CodyncKit
import SwiftUI

/// A row of a card: its icon, its words (a name, or one over a line about it) and a chevron when it leads somewhere.
public struct RowLabel<Icon: View, Words: View>: View {
    private let tint: Color
    private let chevron: Bool
    private let icon: Icon
    private let words: Words

    public init(tint: Color = Palette.text, chevron: Bool = true, @ViewBuilder icon: () -> Icon, @ViewBuilder words: () -> Words) {
        self.tint = tint
        self.chevron = chevron
        self.icon = icon()
        self.words = words()
    }

    public var body: some View {
        HStack(spacing: Space.s12) {
            icon
            VStack(alignment: .leading, spacing: Space.s2) { words }
                .frame(maxWidth: .infinity, alignment: .leading)
            if chevron {
                Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary)
            }
        }
        .foregroundStyle(tint)
        .contentShape(Rectangle())
    }
}

public extension RowLabel where Icon == RowSymbol, Words == Text {
    /// A symbol and a short name.
    init(_ title: String, systemImage: String, tint: Color = Palette.text, chevron: Bool = false) {
        self.init(tint: tint, chevron: chevron) { RowSymbol(systemImage) } words: { Text(L10n.tr(title)) }
    }
}

/// A symbol in the width every row keeps for its icon, so the words under each other line up.
public struct RowSymbol: View {
    private let name: String

    public init(_ name: String) { self.name = name }

    public var body: some View { Image(systemName: name).font(.system(size: 17)).frame(width: 26) }
}

extension View {
    /// A row's icon on a tile of its own, `ground` told apart from what the row stands on.
    func rowTile(_ ground: Color = Palette.surface) -> some View {
        frame(width: 32, height: 32).background(ground, in: RoundedRectangle(cornerRadius: Radius.tile(32), style: .continuous))
    }
}
