import CodyncKit
import SwiftUI

/// One thing a computer can do, how it is, and under them why it isn't ready.
struct CapabilityRow: View {
    let title: String
    let systemImage: String
    let value: String?
    /// Translated already.
    let why: String?
    let chevron: Bool

    private static let icon: CGFloat = 26

    init(_ title: String, systemImage: String, value: String?, why: String?, chevron: Bool = false) {
        self.title = title
        self.systemImage = systemImage
        self.value = value
        self.why = why
        self.chevron = chevron
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s4) {
            HStack(spacing: Space.s12) {
                Image(systemName: systemImage).font(.system(size: 17)).frame(width: Self.icon)
                Text(L10n.tr(title))
                Spacer(minLength: Space.s8)
                if let value { Text(L10n.tr(value)).foregroundStyle(Palette.secondary) }
                if chevron {
                    Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary)
                }
            }
            if let why {
                Text(why).font(.footnote).foregroundStyle(Palette.secondary).padding(.leading, Self.icon + Space.s12)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .foregroundStyle(Palette.text)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}
