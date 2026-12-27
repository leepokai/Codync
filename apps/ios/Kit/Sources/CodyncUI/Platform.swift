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

/// What a glass is for, which decides who takes a touch on it.
enum GlassRole {
    /// A bar, a box or a list over what scrolls: a touch beside its buttons stays on it.
    case surface
    /// A button's own, which answers the touch.
    case button
    /// Inside a button's label, whose `contentShape` covers all of it: the touch is the button's.
    case label
}

extension View {
    /// Liquid Glass: what scrolls underneath shows through. Solid while `LightGlass` says so.
    func glass(in shape: some Shape, as role: GlassRole = .surface) -> some View {
        modifier(GlassSurface(shape: shape, role: role))
    }
}

extension EnvironmentValues {
    /// Set over a page that needn't follow the app's theme (an artifact's): glass there holds enough of the app's own
    /// ground for the app's ink to read on it, on a white page in the dark theme as on a black one in the light.
    @Entry var glassOverPage = false
}

private struct GlassSurface<S: Shape>: ViewModifier {
    let shape: S
    let role: GlassRole
    @Environment(\.glassOverPage) private var overPage

    func body(content: Content) -> some View {
        // design-value-ok: how much of its ground the glass holds, not a fill
        let glass = overPage ? Glass.regular.tint(Palette.glass.opacity(0.8)) : .regular
        let light = LightGlass.shared.reason != nil
        content
            // Behind the same content, which keeps its focus and state when glass turns light.
            .background { if light { shape.fill(Palette.lightGlass).shadow(color: Palette.shadow, radius: 12, y: 4) } }
            // iOS 27's glass keeps its touches itself.
            .background { if #unavailable(iOS 27), role == .surface { TouchStop() } }
            .glassEffect(light ? .identity : glass.interactive(role == .button), in: shape)
    }
}

/// Takes the touches nothing in front of it wants. On iOS 26 glass lets them through to the UIKit view behind it (an
/// artifact's page, the chat's list), which then opens the link that lies there. Only another UIKit view stops them, no
/// `contentShape` does.
private struct TouchStop: UIViewRepresentable {
    func makeUIView(context _: Context) -> UIView { UIView() }
    func updateUIView(_: UIView, context _: Context) {}
}
