import CodyncKit
import SwiftUI

/// The capsule's shape, the desktop's `.command-capsule` (docs/design/visual-language.md, "Slash commands").
enum CapsuleShape {
    static let radius = Radius.xs
    static let padding = Space.s6
    static let icon: CGFloat = 14
    /// Between the symbol and the name.
    static let gap = Space.s4
}

/// A sent message's words, each command it names (`marks`, character offsets) drawn inline as its capsule: its symbol in
/// place of the `/`, then its title leading the text or its name later on, on the fill. One run, so the text wraps around
/// it and its lines go back to the bubble's edge, under a leading one too.
struct CapsuleWords: View {
    let text: String
    let marks: [Range<Int>]
    let commands: [SlashCommand]
    let agentRegistry: (String) -> String
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.displayScale) private var displayScale

    var body: some View {
        styled.font(.body)
            .foregroundStyle(Palette.text)
            .textRenderer(CapsuleRenderer())
            .environment(\.layoutDirection, ReadingDirection.of(text))
            // Read as typed: the symbol stands for the `/`.
            .accessibilityLabel(text)
    }

    private var styled: Text {
        SlashCommands.sentPieces(text, marks: marks, commands: commands).reduce(Text(verbatim: "")) { result, piece in
            switch piece {
            case let .text(words):
                return Text("\(result)\(Text(verbatim: words))")
            case let .capsule(command, label, start):
                // Thin spaces are the capsule's padding and the gap after the symbol; no-break ones, so a line never ends
                // inside the capsule.
                let capsule = Text("\u{202F}\(icon(command))\u{202F}\(Text(verbatim: label).fontWeight(.medium))\u{202F}")
                    .customAttribute(CapsuleMark(start: start))
                return Text("\(result)\(capsule)")
            }
        }
    }

    private func icon(_ command: SlashCommand) -> Text {
        guard command.logo != nil else {
            return Text(Image(systemName: command.icon)).font(.footnote).foregroundStyle(Palette.secondary)
        }
        // A logo is an asset of any size: drawn at the symbol's, as an image the text can hold.
        let renderer = ImageRenderer(content: CommandIcon(command: command, agentRegistry: agentRegistry, font: .footnote, size: CapsuleShape.icon)
            .environment(\.colorScheme, colorScheme))
        renderer.scale = displayScale
        return Text(renderer.uiImage.map { Image(uiImage: $0) } ?? Image(systemName: "terminal")).baselineOffset(-2)
    }
}

/// The run of one inline capsule; `start` tells two apart.
private struct CapsuleMark: TextAttribute {
    let start: Int
}

/// The capsule's fill behind each marked run, one per line it takes.
private struct CapsuleRenderer: TextRenderer {
    func draw(layout: Text.Layout, in context: inout GraphicsContext) {
        for line in layout {
            var fills: [Int: CGRect] = [:]
            for run in line {
                guard let mark = run[CapsuleMark.self] else { continue }
                let rect = run.typographicBounds.rect
                fills[mark.start] = fills[mark.start]?.union(rect) ?? rect
            }
            for rect in fills.values {
                context.fill(Path(roundedRect: rect, cornerRadius: CapsuleShape.radius, style: .continuous), with: .color(Palette.field))
            }
            context.draw(line)
        }
    }
}

/// A command's icon in the `/` list and its capsules: its source's symbol, or the agent's logo for the agent's own
/// commands and skills.
struct CommandIcon: View {
    let command: SlashCommand
    let agentRegistry: (String) -> String
    let font: Font
    let size: CGFloat

    var body: some View {
        if let agent = command.logo {
            AgentIcon(registry: agentRegistry(agent), size: size)
        } else {
            Image(systemName: command.icon).font(font)
        }
    }
}

/// Reads the computer's skills, which a skill's capsule names (the box's and a sent bubble's), once it is reachable: in a
/// bot's chat and a thread alike.
private struct ReadsInstalledSkills: ViewModifier {
    @Environment(BotStore.self) private var model

    func body(content: Content) -> some View {
        content.task(id: model.connection == .online) {
            if model.connection == .online, model.installedSkills.isEmpty { await model.refreshPlugins() }
        }
    }
}

extension View {
    /// The computer's skills read once it is reachable (`ReadsInstalledSkills`).
    func readsInstalledSkills() -> some View { modifier(ReadsInstalledSkills()) }
}
