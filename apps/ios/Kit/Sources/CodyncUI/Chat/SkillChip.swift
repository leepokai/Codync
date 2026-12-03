import CodyncKit
import SwiftUI

/// A skill leading a sent message as one token: its symbol (an agent's own skill: a book) and name, on a fill step, no line.
struct SkillChip: View {
    let command: SlashCommand

    var body: some View {
        HStack(spacing: 4) {
            Image(systemName: command.icon.isEmpty ? "book.pages" : command.icon).font(.footnote)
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
