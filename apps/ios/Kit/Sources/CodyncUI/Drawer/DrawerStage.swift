import CodyncKit
import SwiftUI
import UIKit

extension EnvironmentValues {
    /// The page this is in stands aside for the drawer: what comes to a chat there isn't read yet.
    @Entry var standsAside = false
}

public extension EnvironmentValues {
    /// The page has room for more than one column. `horizontalSizeClass` is the window's, of which a list may take a part.
    @Entry internal(set) var isWidePage = false
}

/// The drawer under a tab's page, which moves aside as a whole.
public struct DrawerStage<Bots: View, Threads: View, Page: View>: View {
    private let drawer: Drawer
    private let bots: Bots
    private let threads: Threads
    private let page: Page

    public init(_ drawer: Drawer, @ViewBuilder bots: () -> Bots, @ViewBuilder threads: () -> Threads, @ViewBuilder page: () -> Page) {
        self.drawer = drawer
        self.bots = bots()
        self.threads = threads()
        self.page = page()
    }

    public var body: some View {
        let open = drawer.stands ? 1 : min(1, drawer.x / drawer.width)
        ZStack(alignment: .leading) {
            panel(.bots, bots, open: open)
            if drawer.listsThreads { panel(.threads, threads, open: open) }
            page
                .environment(\.standsAside, drawer.isOpen)
                .environment(\.isWidePage, drawer.hasWidePage)
                // Until it is back in its place: what is read or tapped by name before that is somewhere else by then.
                .accessibilityHidden(drawer.isShown)
                .background { HiddenTabs(drawer: drawer, hidden: drawer.isShown) }
                .overlay { if drawer.isShown { PageEdge(open: open, tapped: drawer.isOpen ? { drawer.close() } : nil) } }
                .overlay(alignment: .leading) {
                    if drawer.stands { Palette.border.frame(width: 0.5).ignoresSafeArea() }
                }
                .padding(.leading, drawer.stands ? drawer.width : 0)
                .offset(x: drawer.x)
                .background { DrawnPlace(x: drawer.x, drawer: drawer) }
        }
        .background(Palette.background, ignoresSafeAreaEdges: .all)
        // As high as it is without the keyboard over it.
        .onGeometryChange(for: CGSize.self) {
            CGSize(width: $0.size.width, height: $0.size.height + $0.safeAreaInsets.top + $0.safeAreaInsets.bottom)
        } action: { drawer.fit($0) }
        // Its list was told by then (`standsBehind`). From the start: as an account is left, the stage it was set for goes too.
        .onChange(of: drawer.isLeft, initial: true) { drawer.isLeft = false }
        .gesture(DrawerSwipe(drawer: drawer))
    }

    /// One of its lists, kept in its place while the other shows.
    private func panel(_ kind: AnalyticsEvent.DrawerList, _ list: some View, open: CGFloat) -> some View {
        let shown = drawer.shows(kind)
        let inFront = shown && (drawer.isOpen || drawer.stands)
        return list
            .environment(\.standsStill, !shown)
            .environment(\.standsBehind, !inFront || drawer.isLeft)
            .frame(width: drawer.width)
            .offset(x: (open - 1) * 34)
            // Out of the way too, not only clear: a UI test finds its rows by where they are.
            .animation(nil) { $0.opacity(shown ? 1 : 0).offset(x: shown ? 0 : -2 * drawer.width) }
            .allowsHitTesting(shown)
            .accessibilityHidden(!inFront)
            .accessibilityAction(.escape) { drawer.close() }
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
