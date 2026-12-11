import CodyncKit
import SwiftUI

/// The capsule's shape, the desktop's `.command-capsule` (docs/design/visual-language.md, "Slash commands").
enum CapsuleShape {
    static let radius: CGFloat = 7.5
    static let padding: CGFloat = 5
    static let icon: CGFloat = 14
    /// Between the symbol and the name.
    static let gap: CGFloat = 3
}

/// A command leading a sent message as one token: the symbol of where it comes from and its title, on a fill step, no line.
struct CommandCapsule: View {
    let command: SlashCommand
    /// The registry id of an agent (`BotStore.agentRegistry`), for its logo.
    let agentRegistry: (String) -> String

    var body: some View {
        HStack(spacing: CapsuleShape.gap) {
            CommandIcon(command: command, agentRegistry: agentRegistry, font: .footnote, size: CapsuleShape.icon)
                .foregroundStyle(Palette.secondary)
            Text(command.title).font(.body.weight(.medium)).lineLimit(1)
        }
        .foregroundStyle(Palette.text)
        .padding(.horizontal, CapsuleShape.padding)
        .padding(.vertical, 2)
        .background(Palette.field, in: RoundedRectangle(cornerRadius: CapsuleShape.radius, style: .continuous))
        .accessibilityElement(children: .combine)
        .accessibilityLabel("/\(command.name)")
    }
}

/// A sent message's words, each command it names later on (`marks`, character offsets) drawn inline as its capsule: its
/// symbol in place of the `/`, then its name, on the fill. An inline run, so the text still wraps around it.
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
            // Read as typed: the symbol stands for the `/`.
            .accessibilityLabel(text)
    }

    private var styled: Text {
        let chars = Array(text)
        var result = Text(verbatim: ""), done = 0
        for mark in marks {
            let name = String(chars[mark].dropFirst())
            guard let command = commands.first(where: { $0.name == name }) else { continue }
            // Thin spaces are the capsule's padding and the gap after the symbol; no-break ones, so a line never ends
            // inside the capsule.
            let capsule = Text("\u{202F}\(icon(command))\u{202F}\(Text(verbatim: name).fontWeight(.medium))\u{202F}")
                .customAttribute(CapsuleMark(start: mark.lowerBound))
            result = Text("\(result)\(Text(verbatim: String(chars[done..<mark.lowerBound])))\(capsule)")
            done = mark.upperBound
        }
        return Text("\(result)\(Text(verbatim: String(chars[done...])))")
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
