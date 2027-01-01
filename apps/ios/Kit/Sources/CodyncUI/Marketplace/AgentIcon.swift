import CodyncKit
import SwiftUI
import UIKit

/// A coding agent's logo, by ACP registry id or by Codync's id for agents outside the registry, in the agent's
/// official colors (`AgentBrand`); a terminal glyph otherwise.
public struct AgentIcon: View {
    let registry: String?
    let size: CGFloat

    public init(registry: String?, size: CGFloat = 20) {
        self.registry = registry
        self.size = size
    }

    public var body: some View {
        Group {
            if let name = registry.map({ "agent-\($0)" }), Self.exists(name) {
                Image(name, bundle: .module).resizable().scaledToFit()
            } else {
                Image(systemName: "terminal").resizable().scaledToFit().padding(size * 0.1)
            }
        }
        .frame(width: size, height: size)
        .foregroundStyle(AgentBrand.style(registry: registry))
    }

    private struct MenuLogo: Hashable {
        let registry: String?
        let scheme: ColorScheme
        let scale: CGFloat
    }

    /// Drawn once each: a menu's rows are built on every pass of the view it's in, and tell by the image whether they changed.
    @MainActor private static var menuLogos: [MenuLogo: Image] = [:]

    /// The logo as a system menu's row shows it: a menu draws a view's image in ink, so this one is drawn in its colors first.
    @MainActor static func menuImage(registry: String?, in scheme: ColorScheme, scale: CGFloat) -> Image? {
        let logo = MenuLogo(registry: registry, scheme: scheme, scale: scale)
        if let drawn = menuLogos[logo] { return drawn }
        let renderer = ImageRenderer(content: AgentIcon(registry: registry, size: 20).environment(\.colorScheme, scheme))
        renderer.scale = scale
        let image = renderer.uiImage.map { Image(uiImage: $0.withRenderingMode(.alwaysOriginal)) }
        menuLogos[logo] = image
        return image
    }

    static func hasLogo(_ registry: String) -> Bool { exists("agent-" + registry) }

    private static func exists(_ name: String) -> Bool {
        UIImage(named: name, in: .module, with: nil) != nil
    }
}
