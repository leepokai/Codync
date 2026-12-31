import CodyncKit
import SwiftUI

extension View {
    /// A pushed thread page's bar, the chat's: the system navigation bar's glass, its own back (and the swipe back),
    /// `title` in the middle, and on the right the thread's pull request (`pr`), then `trailing` sharing one capsule
    /// (Claude's header: the usage ring and ⋯); the content scrolls under it, softly. Where these leave the title too
    /// little room it stands on a line of its own under the bar; `buttons` names what `trailing` holds, since its room is
    /// looked at again as that changes.
    func threadBar(pr: PullRequest? = nil, buttons: [String?] = [], @ViewBuilder title: () -> some View,
                   @ViewBuilder trailing: () -> some View) -> some View {
        modifier(ThreadBar(title: title(), trailing: trailing(), pr: pr, buttons: buttons))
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
    let buttons: [String?]
    @Environment(\.dynamicTypeSize) private var textSize
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// Counts the reasons to ask again that `Room` doesn't name: another width, an answer that was missed.
    @State private var turn = 0
    @State private var answer: Answer?
    @State private var isInFront = false
    /// The system answered while another page lay over this one, which says nothing of the room.
    @State private var missed = false

    /// What decides whether the title has room in the bar.
    private struct Room: Hashable {
        var turn: Int
        var textSize: DynamicTypeSize
        var hasPull: Bool
        var buttons: [String?]
    }

    /// Whether the system drew the title it was given for a room. It is asked once for each: what it does with the title
    /// as the page leaves says nothing of the room.
    private struct Answer {
        var room: Room
        var isDrawn: Bool
    }

    private var room: Room { Room(turn: turn, textSize: textSize, hasPull: pr != nil, buttons: buttons) }
    /// The title stands under the bar, also while the system is asked about another room.
    private var isUnder: Bool { answer?.isDrawn == false }

    func body(content: Content) -> some View {
        content
            .safeAreaInset(edge: .top, spacing: 0) { if isUnder { line } }
            .onGeometryChange(for: CGFloat.self, of: \.size.width) { old, new in if old != new { turn += 1 } }
            .onAppear {
                isInFront = true
                if missed { (missed, turn) = (false, turn + 1) }
            }
            .onDisappear { isInFront = false }
            .navigationBarTitleDisplayMode(.inline)
            .toolbar(.visible, for: .navigationBar)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    if !isUnder || answer?.room != room {
                        title.modifier(BarTitle { isDrawn in take(Answer(room: room, isDrawn: isDrawn)) }).id(room)
                    }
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
            .padding(.horizontal, Space.s20)
            .padding(.vertical, Space.s6)
            .background(Palette.background)
            .transition(.opacity)
    }

    /// A page opens with its title where it belongs; one that moves later does so in view.
    private func take(_ new: Answer) {
        guard isInFront else { return missed = true }
        guard answer?.room != new.room else { return }
        withAnimation(answer == nil ? nil : Motion.reduced(Motion.layout, reduceMotion)) { answer = new }
    }
}

/// Says whether the system draws a title in its bar, which it does nowhere itself. The bar measures a title and then places
/// the one it has room for; in a page on its way in it may place one without room too, but transparent, and take it away
/// once the page is there.
private struct BarTitle: ViewModifier {
    let isDrawn: (Bool) -> Void
    @State private var mark = Mark()

    func body(content: Content) -> some View {
        content
            // Any frame at all: the bar has measured the title. Two frames of the screen on it has placed it, or hasn't.
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { _ in
                Task {
                    try? await Task.sleep(for: .milliseconds(34))
                    isDrawn(mark.isDrawn)
                }
            }
            .background(Marked(mark: mark))
    }

    /// A view of UIKit's behind the title, which knows whether it is on the screen.
    private struct Marked: UIViewRepresentable {
        let mark: Mark

        func makeUIView(context: Context) -> UIView {
            let view = UIView()
            mark.view = view
            return view
        }

        func updateUIView(_ view: UIView, context: Context) {}
    }

    @MainActor private final class Mark {
        weak var view: UIView?

        var isDrawn: Bool {
            guard let view, view.window != nil else { return false }
            return !sequence(first: view, next: \.superview).contains { $0.alpha == 0 }
        }
    }
}
