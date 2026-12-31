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
    /// Counts the reasons to ask again that `Room` doesn't name: another width, a change while another page lay over this one.
    @State private var turn = 0
    @State private var answer: Answer?
    @State private var isInFront = false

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
                if answer != nil, answer?.room != room { turn += 1 }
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
        guard isInFront, answer?.room != new.room else { return }
        withAnimation(answer == nil ? nil : Motion.reduced(Motion.layout, reduceMotion)) { answer = new }
    }
}

/// Says whether the system draws a title in its bar, which it does nowhere itself. One without room it measures but never
/// places, so that its middle lies on the screen's corner; in a page on its way in it may place it, but transparent, and
/// take it away once the page is there.
private struct BarTitle: ViewModifier {
    let isDrawn: (Bool) -> Void

    func body(content: Content) -> some View {
        content
            .onGeometryChange(for: Bool.self) { $0.frame(in: .global).midY <= 0 } action: { if $0 { isDrawn(false) } }
            .background(Sight(isSeen: isDrawn))
    }

    private struct Sight: UIViewRepresentable {
        let isSeen: (Bool) -> Void

        func makeUIView(context: Context) -> Probe { Probe() }
        func updateUIView(_ probe: Probe, context: Context) { probe.isSeen = isSeen }
    }

    private final class Probe: UIView {
        var isSeen: ((Bool) -> Void)?

        override func didMoveToWindow() {
            super.didMoveToWindow()
            guard window != nil else { return }
            // The bar decides within this turn of the main queue, after it placed what it has.
            DispatchQueue.main.async { [weak self] in
                guard let self, window != nil else { return }
                isSeen?(!sequence(first: self, next: \.superview).contains { $0.alpha == 0 })
            }
        }
    }
}
