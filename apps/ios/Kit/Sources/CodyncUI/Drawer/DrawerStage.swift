import CodyncKit
import SwiftUI
import UIKit

extension EnvironmentValues {
    /// The page this is in stands aside for the drawer: what comes to a chat there isn't read yet.
    @Entry var standsAside = false
}

/// The drawer under a tab's page, which moves aside as a whole. `swipes`: whether a swipe on the page opens it.
public struct DrawerStage<Panel: View, Page: View>: View {
    private let drawer: Drawer
    private let swipes: Bool
    private let panel: Panel
    private let page: Page

    public init(_ drawer: Drawer, swipes: Bool, @ViewBuilder panel: () -> Panel, @ViewBuilder page: () -> Page) {
        self.drawer = drawer
        self.swipes = swipes
        self.panel = panel()
        self.page = page()
    }

    public var body: some View { if Trial.without("stage") { page } else { stage } }

    private var stage: some View {
        let open = min(1, drawer.x / drawer.width)
        return staged(open)
    }

    @ViewBuilder private func staged(_ open: CGFloat) -> some View {
        let whole =
        ZStack(alignment: .leading) {
            panel
                .environment(\.standsStill, !drawer.isShown)
                .environment(\.standsBehind, !drawer.isOpen)
                .frame(width: drawer.width)
                .offset(x: (open - 1) * 34)
                // Out of the way too, not only clear: a UI test finds its rows by where they are.
                .animation(nil) { $0.opacity(drawer.isShown ? 1 : 0).offset(x: drawer.isShown ? 0 : -2 * drawer.width) }
                .allowsHitTesting(drawer.isShown)
                .accessibilityHidden(!drawer.isOpen)
                .accessibilityAction(.escape) { drawer.close() }
            page
                .environment(\.standsAside, drawer.isOpen)
                // Until it is back in its place: what is read or tapped by name before that is somewhere else by then.
                .accessibilityHidden(drawer.isShown)
                .background { if !Trial.without("hidden") { HiddenTabs(drawer: drawer, hidden: drawer.isShown) } }
                .overlay { if drawer.isShown { PageEdge(open: open, tapped: drawer.isOpen ? { drawer.close() } : nil) } }
                .offset(x: drawer.x)
                .background { DrawnPlace(x: drawer.x, drawer: drawer) }
        }
        .background(Palette.background, ignoresSafeAreaEdges: .all)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { drawer.fit($0) }
        if Trial.without("swipe") { whole } else { whole.gesture(DrawerSwipe(drawer: drawer, enabled: swipes)) }
    }
}

/// Hides the page's tabs from VoiceOver, which SwiftUI's own way doesn't: the system keeps them in a controller of their own.
private struct HiddenTabs: UIViewControllerRepresentable {
    let drawer: Drawer
    let hidden: Bool

    func makeUIViewController(context _: Context) -> UIViewController {
        let place = UIViewController()
        place.view.isUserInteractionEnabled = false
        drawer.ground = place.view
        return place
    }

    func updateUIViewController(_ place: UIViewController, context _: Context) {
        for case let tabs as UITabBarController in place.parent?.children ?? [] {
            // Each tab's own view: for the one around them the system answers itself once VoiceOver or a UI test asks.
            for tab in tabs.children { tab.viewIfLoaded?.accessibilityElementsHidden = hidden }
        }
    }
}

/// What tells the page from the drawer beside it: a veil over it, round at its left corners, a line along them, and the
/// drawer's own color outside. No shadow: it would be drawn again at every step.
private struct PageEdge: View {
    let open: CGFloat
    /// Nil while the page is on its way back, which leaves it its own taps.
    let tapped: (() -> Void)?

    var body: some View {
        ZStack {
            Corners().fill(Palette.background)
            Corners.page.fill(Palette.fieldStrong).strokeBorder(Palette.border, lineWidth: 0.5).opacity(open)
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .overlay {
            if let tapped {
                Button(action: tapped) { Color.clear.contentShape(Rectangle()) }
                    .buttonStyle(.plain)
                    .accessibilityLabel(L10n.tr("Close"))
                    .accessibilityIdentifier("close-drawer")
            }
        }
        .ignoresSafeArea()
    }
}

/// The two left corners outside the page's round ones. The page itself isn't cut: a clip takes the bars' room off it.
private struct Corners: Shape {
    /// Close to the phone's own.
    private static let radius: CGFloat = 50
    /// The page, round where they are.
    static let page = UnevenRoundedRectangle(topLeadingRadius: radius, bottomLeadingRadius: radius, style: .continuous)

    func path(in rect: CGRect) -> Path {
        Path(CGRect(x: rect.minX, y: rect.minY, width: 2 * Self.radius, height: rect.height)).subtracting(Self.page.path(in: rect))
    }
}

/// Tells the drawer where an animation has the page at each of its steps.
private struct DrawnPlace: View, @MainActor Animatable {
    var x: CGFloat
    let drawer: Drawer

    var animatableData: CGFloat {
        get { x }
        set { x = newValue }
    }

    var body: some View {
        let _ = drawer.drawn = x
        Color.clear
    }
}
