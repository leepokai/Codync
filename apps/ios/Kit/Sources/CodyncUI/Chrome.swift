import CodyncKit
import SwiftUI
import UIKit

// Codync's own screen chrome: modals and screen headers (`IconButton` and `ModalHeader` live in CodyncKit, for the share extension).
// Present with `.codyncSheet`, title with `ModalHeader` / `ScreenHeader`.
// The iPhone bot list and conversation use the native navigation toolbar for Liquid Glass.
// Every transition animates (Motion.layout / Motion.fade), honoring Reduce Motion.

// MARK: - Headers

/// A full screen's top bar (replaces the navigation bar): leading, centered title, trailing. The title gets what the
/// buttons leave, and a second line there, so the app's own words show whole (Android `ScreenHeader`).
public struct ScreenHeader<Leading: View, Title: View, Trailing: View>: View {
    let leading: Leading
    let title: Title
    let trailing: Trailing

    public init(@ViewBuilder leading: () -> Leading, @ViewBuilder title: () -> Title, @ViewBuilder trailing: () -> Trailing) {
        self.leading = leading()
        self.title = title()
        self.trailing = trailing()
    }

    public var body: some View {
        HeaderBar {
            HStack(spacing: Space.s6) { leading }
            HStack(spacing: Space.s6) { trailing }
            ZStack { title }.lineLimit(2).multilineTextAlignment(.center)
        }
        .padding(.horizontal, Space.s12)
        .frame(height: 52)
        .background(Palette.background)
        // The bar's height is fixed: its words grow with the reader's text size as far as two lines of them fill it.
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
    }
}

/// A bar's buttons at both ends, then its title: in the middle as long as it has room there beside them.
private struct HeaderBar: Layout {
    private let gap = Space.s6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        let ideal = subviews.map { $0.sizeThatFits(.unspecified) }
        return CGSize(width: proposal.width ?? ideal.map(\.width).reduce(2 * gap, +),
                      height: proposal.height ?? ideal.map(\.height).max() ?? 0)
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        let whole = ProposedViewSize(bounds.size)
        let start = subviews[0].sizeThatFits(whole)
        let rest = ProposedViewSize(width: bounds.width - start.width, height: bounds.height)
        let end = subviews[1].sizeThatFits(rest)
        subviews[0].place(at: CGPoint(x: bounds.minX, y: bounds.midY), anchor: .leading, proposal: whole)
        subviews[1].place(at: CGPoint(x: bounds.maxX, y: bounds.midY), anchor: .trailing, proposal: rest)
        let left = bounds.minX + (start.width == 0 ? 0 : start.width + gap)
        let right = bounds.maxX - (end.width == 0 ? 0 : end.width + gap)
        let room = ProposedViewSize(width: max(0, right - left), height: bounds.height)
        let words = subviews[2].sizeThatFits(room).width
        subviews[2].place(at: CGPoint(x: max(left, min(bounds.midX - words / 2, right - words)), y: bounds.midY), anchor: .leading, proposal: room)
    }
}

public extension View {
    /// What a list shows in the system's bar: its title over a quiet `line` about it. Where a narrow phone's buttons leave
    /// too little room the line goes first, then the title: the list's tab says the same word.
    func listTitle(_ title: String, over line: TitleLine) -> some View {
        navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .principal) { ListTitle(title: title, line: line) } }
    }
}

/// What stands under a list's title.
public enum TitleLine {
    /// The app's own words: whole or not at all.
    case words(String)
    /// A name, which ends in "…" where it has to.
    case name(String)
}

/// Drawn as the system draws a title with a line under it.
struct ListTitle: View {
    let title: String
    let line: TitleLine

    var body: some View {
        ViewThatFits(in: .horizontal) {
            VStack(alignment: .leading, spacing: 0) {
                heading
                under
            }
            VStack(alignment: .leading, spacing: 0) {
                heading
                // Only the title decides whether there is room.
                if case .name = line { under.frame(minWidth: 0, idealWidth: 0) }
            }
            Color.clear.frame(width: 0, height: 0)
        }
        .lineLimit(1)
        // As far as the system's own titles grow.
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
    }

    private var heading: some View {
        Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text).accessibilityAddTraits(.isHeader)
    }

    @ViewBuilder private var under: some View {
        switch line {
        case .words(let text), .name(let text):
            if !text.isEmpty { Text(text).font(.caption).foregroundStyle(Palette.secondary) }
        }
    }
}

/// The back button for a pushed screen.
public struct BackButton: View {
    let action: () -> Void

    public init(action: @escaping () -> Void) { self.action = action }

    public var body: some View {
        IconButton("Back", systemImage: "chevron.left", action: action)
    }
}

// MARK: - Modals

public extension View {
    /// Presents a Codync modal as the system bottom sheet, in a `NavigationStack` of its own.
    /// Content titles itself with `ModalHeader` (the stack's system bar) and closes with `\.dismissModal`.
    func codyncSheet<Sheet: View>(isPresented: Binding<Bool>, stack: SheetStack = .provided,
                                  @ViewBuilder content: @escaping () -> Sheet) -> some View {
        modifier(CodyncSheet(isPresented: isPresented, stack: stack, sheet: content))
    }

    func codyncSheet<Item: Identifiable, Sheet: View>(item: Binding<Item?>, stack: SheetStack = .provided,
                                                      @ViewBuilder content: @escaping (Item) -> Sheet) -> some View {
        modifier(CodyncItemSheet(item: item, stack: stack, sheet: content))
    }

    /// Presents a full-window layer the content draws itself (dialogs, the remote screen), fading in and out.
    /// `close` animates it away.
    func codyncOverlay<Layer: View>(isPresented: Binding<Bool>, @ViewBuilder content: @escaping (_ close: @escaping () -> Void) -> Layer) -> some View {
        modifier(CodyncOverlay(isPresented: isPresented, layer: content))
    }

}

/// Keeps the last item on screen while the sheet slides away after the item is cleared.
private struct CodyncItemSheet<Item: Identifiable, Sheet: View>: ViewModifier {
    @Binding var item: Item?
    let stack: SheetStack
    let sheet: (Item) -> Sheet
    @State private var last: Item?

    func body(content: Content) -> some View {
        let shown = Binding(get: { item != nil }, set: { if !$0 { item = nil } })
        content
            .modifier(CodyncSheet(isPresented: shown, stack: stack, sheet: { (item ?? last).map(sheet) }))
            .onChange(of: item?.id, initial: true) { if item != nil { last = item } }
    }
}

/// The stack `.codyncSheet` puts its content in, its bar shown only while the content puts something there.
private struct SheetStackRoot<Content: View>: View {
    @ViewBuilder let content: Content
    @State private var showsBar = false

    var body: some View {
        NavigationStack {
            content
                .toolbar(showsBar ? .automatic : .hidden, for: .navigationBar)
                .onPreferenceChange(ShowsSystemBar.self) { shows in MainActor.assumeIsolated { showsBar = shows } }
        }
    }
}

/// Where a sheet's `NavigationStack` comes from.
public enum SheetStack: Sendable {
    /// `.codyncSheet` puts the content in one.
    case provided
    /// The content is a `NavigationStack` with a path of its own (the folder picker): stacks don't nest.
    case own
}

/// The system sheet: its own slide, grabber and swipe down, nothing hand-built.
@MainActor private struct CodyncSheet<Sheet: View>: ViewModifier {
    @Binding var isPresented: Bool
    let stack: SheetStack
    let sheet: () -> Sheet
    @State private var held = Held<() -> Sheet>()

    func body(content: Content) -> some View {
        let _ = (held.value = sheet)
        content.quietPresentation(shown: isPresented) {
            $0.sheet(isPresented: $isPresented) {
                GrabbedSheet {
                    switch stack {
                    case .provided: SheetStackRoot { HeldView { held.value?() } }
                    case .own: HeldView { held.value?() }
                    }
                }
                .environment(\.dismissModal, DismissModalAction { isPresented = false })
            }
        }
        .closesBehind($isPresented)
    }
}

/// A sheet's content with its grabber, hidden while a page in it takes taps where the grabber is (`takesGrabberTaps`).
private struct GrabbedSheet<Content: View>: View {
    @ViewBuilder let content: Content
    @State private var grabber = SheetGrabber()

    var body: some View {
        content
            .environment(\.sheetGrabber, grabber)
            .presentationDragIndicator(grabber.pages == 0 ? .visible : .hidden)
    }
}

@MainActor @Observable private final class SheetGrabber {
    /// The pages on screen that take taps where it is: two while one slides over the other.
    var pages = 0
}

private extension EnvironmentValues {
    @Entry var sheetGrabber: SheetGrabber?
}

private struct TakesGrabberTaps: ViewModifier {
    @Environment(\.sheetGrabber) private var grabber

    func body(content: Content) -> some View {
        content
            .onAppear { grabber?.pages += 1 }
            .onDisappear { grabber?.pages -= 1 }
    }
}

public extension View {
    /// For a page whose bar has a button in its middle: a tap on a sheet's grabber closes the sheet, and the system takes
    /// taps for it as far down as that button. The sheet still closes by a swipe down.
    func takesGrabberTaps() -> some View { modifier(TakesGrabberTaps()) }
}

@MainActor private struct CodyncOverlay<Layer: View>: ViewModifier {
    @Binding var isPresented: Bool
    let layer: (_ close: @escaping () -> Void) -> Layer
    @State private var held = Held<(_ close: @escaping () -> Void) -> Layer>()

    func body(content: Content) -> some View {
        let _ = (held.value = layer)
        content.quietPresentation(shown: isPresented) {
            $0.fullScreenCover(isPresented: $isPresented) {
                FadeLayer(close: { isPresented = false }, layer: { close in HeldView { held.value?(close) } })
                    .presentationBackground(.clear)
            }
            .transaction(value: isPresented) { $0.disablesAnimations = true }
        }
        .closesBehind($isPresented)
    }
}

extension View {
    /// Applies a presentation modifier (`.sheet`, `.fullScreenCover`, `.photosPicker`) that runs again only when what it
    /// presents opens or closes. Any of them running again re-sends the content of whatever is presented, which resolves
    /// the icons of a system menu open there anew and so rebuilds it, and a press during a rebuild is lost. So they can't
    /// run with every render of the screen behind. Directly, only for what the system draws (`.photosPicker`): content of
    /// our own would freeze here, so it goes through `.codyncSheet` or `.codyncOverlay`, which keep it live with `Held`.
    func quietPresentation<Presenter: View>(shown: Bool, @ViewBuilder _ presenter: @escaping (Color) -> Presenter) -> some View {
        background { QuietPresenter(shown: shown, presenter: presenter).equatable() }
    }
}

private struct QuietPresenter<Presenter: View>: View, Equatable {
    let shown: Bool
    let presenter: (Color) -> Presenter

    nonisolated static func == (lhs: Self, rhs: Self) -> Bool { lhs.shown == rhs.shown }

    var body: some View { presenter(.clear) }
}

/// What's presented, as of the latest render of the screen behind it.
@MainActor @Observable private final class Held<Value> {
    var value: Value?
}

/// Reads `Held` in a body of its own, which is what updates when it changes.
private struct HeldView<Content: View>: View {
    @ViewBuilder let content: () -> Content

    var body: some View { content() }
}

struct FadeLayer<Layer: View>: View {
    let close: () -> Void
    let layer: (_ close: @escaping () -> Void) -> Layer
    @State private var shown = false
    /// What the layer covers once it extends past the bars, in global space.
    @State private var extent = CGRect.null
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        GeometryReader { geometry in
            layer(animateClose)
                .environment(\.dismissModal, DismissModalAction { animateClose() })
                // Preserve safe areas for controls (including the screen viewer's toolbar),
                // but composite the fade over the whole screen so the scrim cannot be clipped.
                .safeAreaPadding(extended(beyond: geometry))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .opacity(shown ? 1 : 0)
                .ignoresSafeArea(.container)
        }
        .background {
            // Not the layer's own frame: one that needs more room than the screen has is larger, and would be given
            // more padding for it, and be larger again, without end.
            Color.clear
                .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { extent = $0 }
                .ignoresSafeArea(.container)
        }
        .onAppear { withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { shown = true } }
    }

    /// How far the layer reaches past the safe area, given back to its controls as padding. Measured rather
    /// than read from the safe area insets: those include an open keyboard, which the layer doesn't extend
    /// under, so the keyboard would count twice (the remote screen's key row floated mid-screen).
    private func extended(beyond geometry: GeometryProxy) -> EdgeInsets {
        extent.isNull ? geometry.safeAreaInsets : Self.overhang(of: extent, past: geometry.frame(in: .global))
    }

    /// How far `layer` reaches past `safe` on each edge (none where it stops inside).
    nonisolated static func overhang(of layer: CGRect, past safe: CGRect) -> EdgeInsets {
        EdgeInsets(top: max(0, safe.minY - layer.minY), leading: max(0, safe.minX - layer.minX),
                   bottom: max(0, layer.maxY - safe.maxY), trailing: max(0, layer.maxX - safe.maxX))
    }

    private func animateClose() {
        withAnimation(Motion.reduced(Motion.fade, reduceMotion)) {
            shown = false
        } completion: {
            var t = Transaction()
            t.disablesAnimations = true
            withTransaction(t) { close() }
        }
    }
}

/// Keeps the swipe back working on screens whose navigation bar we replaced: the edge swipe and the swipe anywhere on
/// the page (iOS 26), which the system refuses while its bar is hidden. Every page of a stack that hides the bar
/// carries it, its root too: the page shown holds both swipes and gives them back to the system as it goes, so a
/// native page in the same stack swipes as the system has it.
public struct SwipeBackEnabler: UIViewControllerRepresentable {
    public init() {}

    public func makeUIViewController(context: Context) -> Controller { Controller() }
    public func updateUIViewController(_ controller: Controller, context: Context) {}

    public final class Controller: UIViewController, UIGestureRecognizerDelegate {
        /// Each swipe this page holds, with the system's delegate for it (never another page's).
        private var held: [(swipe: UIGestureRecognizer, system: UIGestureRecognizerDelegate?)] = []

        // On appearing, not on joining its parent: a page pushed inside a sheet joins it before the navigation
        // controller holds it, and never got the swipe.
        override public func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            guard let navigationController else { return }
            held = [navigationController.interactivePopGestureRecognizer, navigationController.interactiveContentPopGestureRecognizer]
                .compactMap { $0 }
                .map { swipe in (swipe, (swipe.delegate as? Controller)?.system(of: swipe) ?? swipe.delegate) }
            for (swipe, _) in held { swipe.delegate = self }
        }

        override public func viewDidDisappear(_ animated: Bool) {
            super.viewDidDisappear(animated)
            for (swipe, system) in held where swipe.delegate === self { swipe.delegate = system }
        }

        private func system(of swipe: UIGestureRecognizer) -> UIGestureRecognizerDelegate? {
            held.first { $0.swipe === swipe }?.system
        }

        public func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
            guard let navigationController, navigationController.viewControllers.count > 1 else { return false }
            // The swipe anywhere starts only on a drag to the right, so the page still scrolls.
            guard gestureRecognizer === navigationController.interactiveContentPopGestureRecognizer,
                  let pan = gestureRecognizer as? UIPanGestureRecognizer else { return true }
            let velocity = pan.velocity(in: pan.view)
            return velocity.x > abs(velocity.y)
        }
    }
}

public extension View {
    /// Hides the system navigation bar (we draw `ScreenHeader`) and keeps swipe-back.
    func hidesSystemNavigationBar() -> some View {
        toolbar(.hidden, for: .navigationBar)
            .background(SwipeBackEnabler().frame(width: 0, height: 0))
    }
}

/// A quiet "Beta" pill beside a feature still in beta.
public struct BetaTag: View {
    public init() {}

    public var body: some View {
        Text(L10n.tr("Beta"))
            .font(.caption.weight(.semibold))
            .foregroundStyle(Palette.secondary)
            .padding(.horizontal, Space.s6)
            .padding(.vertical, Space.s2)
            .background(Palette.bubbleAgent, in: Capsule())
    }
}
