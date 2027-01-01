import CodyncKit
import SwiftUI

/// Pictures as a system menu's row shows them: a menu draws a view's image in ink, so these are drawn in their colors first.
@MainActor enum MenuImage {
    private struct Drawing: Hashable {
        let of: AnyHashable
        let scheme: ColorScheme
        let scale: CGFloat
    }

    /// Drawn once each: a menu's rows are built on every pass of the view it's in, and tell by the image whether they changed.
    private static var drawn: [Drawing: Image] = [:]

    /// An agent's logo, by its registry id.
    static func agent(_ registry: String?, in scheme: ColorScheme, scale: CGFloat) -> Image? {
        image(of: registry, in: scheme, scale: scale) { AgentIcon(registry: registry, size: 20) }
    }

    /// A bot's character, or the icon the user gave it.
    static func face(of bot: Bot, in scheme: ColorScheme, scale: CGFloat) -> Image? {
        image(of: Face(shape: bot.avatarShape, color: bot.avatarColor, icon: bot.customIcon), in: scheme, scale: scale) {
            CharacterAvatar(shape: bot.avatarShape, color: bot.avatarColor, size: 24, still: true, customIcon: bot.customIcon)
        }
    }

    private struct Face: Hashable {
        let shape: String
        let color: String
        let icon: CustomIcon?
    }

    private static func image(of key: some Hashable, in scheme: ColorScheme, scale: CGFloat, @ViewBuilder _ picture: () -> some View) -> Image? {
        let drawing = Drawing(of: AnyHashable(key), scheme: scheme, scale: scale)
        if let image = drawn[drawing] { return image }
        let renderer = ImageRenderer(content: picture().environment(\.colorScheme, scheme))
        renderer.scale = scale
        let image = renderer.uiImage.map { Image(uiImage: $0.withRenderingMode(.alwaysOriginal)) }
        drawn[drawing] = image
        return image
    }
}
