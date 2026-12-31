@testable import CodyncUI
import SwiftUI
import Testing

/// What a narrow phone's bar leaves of a thread's face and title.
@MainActor @Suite struct FacedTitleTests {
    /// Whether the face stands before `title` in a bar that leaves both `room`.
    private func showsFace(_ title: String, in room: CGFloat) async -> Bool {
        var faced = false
        let bar = FacedTitle { Color.clear.frame(width: 22, height: 22).onAppear { faced = true } } words: { Text(title).font(.body).lineLimit(1) }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: room, height: 44))
        window.rootViewController = UIHostingController(rootView: bar.dynamicTypeSize(.large))
        window.isHidden = false
        window.layoutIfNeeded()
        await Task.yield()
        return faced
    }

    @Test func theFaceGivesALongTitleItsPlaceWhereTheButtonsLeaveLittle() async {
        let long = "Rework the sync engine so offline edits merge"
        #expect(await showsFace(long, in: 170))
        #expect(await !showsFace(long, in: 100))
    }

    @Test func aTitleThatFitsBesideTheFaceKeepsIt() async {
        #expect(await showsFace("Fix it", in: 100))
    }
}
