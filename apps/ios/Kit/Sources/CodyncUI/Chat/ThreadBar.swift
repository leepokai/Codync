import CodyncKit
import SwiftUI

extension View {
    /// A pushed thread page's bar, the chat's: the system navigation bar's glass, its own back (and the swipe back),
    /// `title` in the middle, and on the right the thread's pull request (`pr`), then `trailing` sharing one capsule
    /// (Claude's header: the usage ring and ⋯); the content scrolls under it, softly. Where these leave the title too
    /// little room it stands on a line of its own under the bar.
    func threadBar(pr: PullRequest? = nil, @ViewBuilder title: () -> some View, @ViewBuilder trailing: () -> some View) -> some View {
        modifier(ThreadBar(title: title(), trailing: trailing(), pr: pr))
            .scrollEdgeEffectStyle(.soft, for: .top)
    }

    /// The bar with nothing on its right (a thread still to start).
    func threadBar(@ViewBuilder title: () -> some View) -> some View {
        threadBar(title: title) { EmptyView() }
    }
}

private struct ThreadBar<Title: View, Trailing: View>: ViewModifier {
    let title: Title
    let trailing: Trailing
    let pr: PullRequest?
    @State private var room = TitleRoom()

    func body(content: Content) -> some View {
        content
            .safeAreaInset(edge: .top, spacing: 0) { if room.isShort { line } }
            .background(PageWatch(room: room))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar(.visible, for: .navigationBar)
            .toolbar {
                // It stays in the bar while it stands under it, unseen: the system puts it back as its room comes back.
                ToolbarItem(placement: .principal) {
                    title.opacity(room.isShort ? 0 : 1).accessibilityHidden(room.isShort).background(TitleMark(room: room))
                }
                if let pr {
                    ToolbarItem(placement: .topBarTrailing) { PullChip(pr: pr) }
                    ToolbarSpacer(.fixed, placement: .topBarTrailing)
                }
                ToolbarItemGroup(placement: .topBarTrailing) { trailing }
            }
    }

    /// The title under the bar, as large as the bar lets it grow.
    private var line: some View {
        title
            .dynamicTypeSize(...DynamicTypeSize.xxLarge)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, Space.s20).padding(.vertical, Space.s6)
            .background(Palette.background)
            .transition(.opacity)
    }
}

/// Whether the system has room for a page's title in its bar, which it says nowhere: where the bar's buttons leave too
/// little it takes the whole title off the screen, and puts it back as they give the room up.
@MainActor @Observable private final class TitleRoom {
    enum Page { case arriving, inFront, away }

    private(set) var isShort = false
    /// A view of UIKit's behind the title, which knows whether it is on the screen; nil for a bar without a title.
    @ObservationIgnored var mark: UIView?
    /// On its way out, or under another page, where the title is says nothing of its room.
    @ObservationIgnored var page = Page.arriving
    @ObservationIgnored private var looking: Task<Void, Never>?

    /// The title came or went, or its page came to the front: it is looked at once two frames pass without another change.
    func look() {
        looking?.cancel()
        looking = Task {
            try? await Task.sleep(for: .milliseconds(34))
            guard !Task.isCancelled, page != .away, let mark else { return }
            // A page on its way in may hold a title without room transparent, and take it off only once it is there.
            let isShort = mark.window == nil || sequence(first: mark, next: \.superview).contains { $0.alpha == 0 }
            guard isShort != self.isShort else { return }
            // A page opens with its title where it belongs; one that moves later does so in view.
            withAnimation(page == .arriving ? nil : Motion.reduced(Motion.layout, UIAccessibility.isReduceMotionEnabled)) {
                self.isShort = isShort
            }
        }
    }
}

private struct TitleMark: UIViewRepresentable {
    let room: TitleRoom

    func makeUIView(context: Context) -> Mark {
        let mark = Mark()
        mark.room = room
        room.mark = mark
        room.look()
        return mark
    }

    func updateUIView(_ mark: Mark, context: Context) {}

    final class Mark: UIView {
        weak var room: TitleRoom?

        override func didMoveToWindow() {
            super.didMoveToWindow()
            room?.look()
        }
    }
}

/// Tells a title's room where its page is.
private struct PageWatch: UIViewControllerRepresentable {
    let room: TitleRoom

    func makeUIViewController(context: Context) -> Controller {
        let controller = Controller()
        controller.room = room
        return controller
    }

    func updateUIViewController(_ controller: Controller, context: Context) {}

    final class Controller: UIViewController {
        weak var room: TitleRoom?

        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            room?.page = .inFront
            room?.look()
        }

        override func viewWillDisappear(_ animated: Bool) {
            super.viewWillDisappear(animated)
            room?.page = .away
        }
    }
}
