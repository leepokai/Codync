import CodyncKit
import SwiftUI
import UIKit

// Codync's own screen chrome: modals and screen headers (`IconButton` and `ModalHeader` live in CodyncKit, for the share extension).
// Present with `.codyncSheet`, title with `ModalHeader` / `ScreenHeader`.
// The iPhone bot list and conversation use the native navigation toolbar for Liquid Glass.
// Every transition animates (Motion.layout / Motion.fade), honoring Reduce Motion.

// MARK: - Headers

/// A full screen's top bar (replaces the navigation bar): leading, centered title, trailing.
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
        ZStack {
            title.frame(maxWidth: .infinity)
            HStack(spacing: Space.s6) {
                leading
                Spacer(minLength: Space.s8)
                trailing
            }
        }
        .padding(.horizontal, Space.s12)
        .frame(height: 52)
        .background(Palette.background)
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
                Group {
                    switch stack {
                    case .provided: SheetStackRoot { HeldView { held.value?() } }
                    case .own: HeldView { held.value?() }
                    }
                }
                .environment(\.dismissModal, DismissModalAction { isPresented = false })
                .presentationDragIndicator(.visible)
            }
        }
    }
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
    /// The layer's frame once it extends past the bars, in global space.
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
