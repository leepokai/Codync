import CodyncKit
import SwiftUI
import UIKit

enum Pasteboard {
    static func copy(_ text: String?) {
        guard let text else { return }
        UIPasteboard.general.string = text
    }
}

extension View {
    func plainTextInput() -> some View {
        textInputAutocapitalization(.never).autocorrectionDisabled()
    }
}

extension View {
    /// Liquid Glass: what scrolls underneath shows through. `interactive`: a button's own, which answers a touch.
    func glass(in shape: some Shape, interactive: Bool = false) -> some View {
        modifier(GlassSurface(shape: shape, interactive: interactive))
    }
}

extension EnvironmentValues {
    /// Set over a page that needn't follow the app's theme (an artifact's): glass there holds enough of the app's own
    /// ground for the app's ink to read on it, on a white page in the dark theme as on a black one in the light.
    @Entry var glassOverPage = false
}

private struct GlassSurface<S: Shape>: ViewModifier {
    let shape: S
    let interactive: Bool
    @Environment(\.glassOverPage) private var overPage

    func body(content: Content) -> some View {
        // design-value-ok: how much of its ground the glass holds, not a fill
        let glass = overPage ? Glass.regular.tint(Palette.glass.opacity(0.8)) : .regular
        content.glassEffect(glass.interactive(interactive), in: shape)
    }
}
