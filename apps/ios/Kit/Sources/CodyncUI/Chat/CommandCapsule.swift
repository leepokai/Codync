import CodyncKit
import SwiftUI

/// A command leading a sent message as one token: the symbol of where it comes from and its title, on a fill step, no line.
struct CommandCapsule: View {
    let command: SlashCommand

    var body: some View {
        HStack(spacing: 4) {
            Image(systemName: command.icon).font(.footnote)
            Text(command.title).font(.body.weight(.medium)).lineLimit(1)
        }
        .foregroundStyle(Palette.text)
        .padding(.horizontal, 8)
        .padding(.vertical, 2)
        .background(Palette.field, in: Capsule())
        .accessibilityElement(children: .combine)
        .accessibilityLabel("/\(command.name)")
    }
}
