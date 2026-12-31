import SwiftUI
import Testing
import UIKit
@testable import CodyncUI

/// A conversation 5,000 long, read from its end.
private struct Reader {
    var reading = ReadingBack()
    var offset: CGFloat = 5000
    var end: CGFloat = 5000

    init() { reading.move(to: offset, end: end) }

    /// The finger moves the conversation `by`, up when less than nothing, in steps as a scroll has them.
    mutating func move(_ by: CGFloat) {
        for _ in 0..<10 {
            offset += by / 10
            reading.move(to: offset, end: end)
        }
    }
}

@Test func theTabsGoOnTheWayBackAndComeOnTheWayDown() {
    var reader = Reader()
    reader.move(-85)
    #expect(!reader.reading.isOn, "close to the newest message")
    reader.move(-20)
    #expect(reader.reading.isOn)
    reader.move(20)
    #expect(reader.reading.isOn, "a finger that wavers")
    reader.move(-400)
    reader.move(30)
    #expect(!reader.reading.isOn)
    reader.move(-20)
    #expect(!reader.reading.isOn, "wavering the other way")
    reader.move(-10)
    #expect(reader.reading.isOn)
}

/// What a row does as it gets its height, or a reply as it is written, moved the tabs in and out under the finger.
@Test func whatGrowsIsNotTheReadersDoing() {
    var reader = Reader()
    reader.move(-300)
    #expect(reader.reading.isOn)
    // An earlier message was taller than it was counted: the offset moves so that what shows stays.
    (reader.offset, reader.end) = (reader.offset + 420, reader.end + 420)
    reader.move(-1)
    #expect(reader.reading.isOn)

    reader.move(40)
    #expect(!reader.reading.isOn)
    reader.end += 300
    reader.move(-1)
    #expect(!reader.reading.isOn, "a reply grew")
}

@Test(arguments: [(34, 80, 28), (0, 68, 16), (21, 68, 16)] as [(CGFloat, CGFloat, CGFloat)])
func aPagesEndStandsOverTheTabsOrInTheirPlace(kept: CGFloat, onRow: CGFloat, without: CGFloat) {
    // A box has 8 of its own under it.
    #expect(kept + PageEnd.room(over: kept, onRow: true) + 8 == onRow)
    #expect(kept + PageEnd.room(over: kept, onRow: false) + 8 == without)
    #expect(PageEnd.room(over: 336, onRow: true) == 0 && PageEnd.room(over: 336, onRow: false) == 0, "right over a keyboard")
}

@MainActor @Observable private final class Page {
    var following = true
    var readsBack = false
    /// Where its box stands on the screen.
    var box = CGRect.zero
}

private struct PageView: View {
    @Bindable var page: Page

    var body: some View {
        ConversationList(rows: (0..<40).map { i in ConversationRow("message-\(i)") { Text("Message \(i)").frame(height: 60) } }, following: $page.following)
            .pageEnd(readsBack: $page.readsBack) {
                Color.clear.frame(height: 48).onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { page.box = $0 }
            }
    }
}

/// The scroll view as a finger on it has it: iOS puts none on a list in a test.
private final class FingerScroll: UIScrollView {
    override var isTracking: Bool { true }
}

@MainActor @Test func theBoxComesDownToTheTabsPlaceAndTheConversationsEndStays() async throws {
    let page = Page()
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    window.rootViewController = UIHostingController(rootView: PageView(page: page))
    window.makeKeyAndVisible()
    defer { window.isHidden = true }
    window.layoutIfNeeded()
    let list = try #require(conversation(in: window))
    #expect(await until { list.contentOffset.y > 0 && abs(list.contentOffset.y - list.endOffset) < 1 })
    let (box, end) = (page.box, list.contentInset.bottom)

    let finger = FingerScroll()
    let told = try #require(list.delegate)
    func drag(_ by: CGFloat) {
        for _ in 0..<10 {
            // Moved with nobody's finger on it, the list would say so before the finger does.
            list.delegate = nil
            list.contentOffset.y += by / 10
            list.delegate = told
            finger.contentOffset.y = list.contentOffset.y
            told.scrollViewDidScroll?(finger)
        }
    }
    finger.contentOffset.y = list.contentOffset.y
    told.scrollViewWillBeginDragging?(finger)
    drag(-200)
    #expect(await until { page.readsBack && !page.following })
    #expect(await until { page.box.minY == box.minY + PageEnd.row })
    #expect(list.contentInset.bottom == end)

    page.following = true
    #expect(await until { !page.readsBack }, "Jump to latest")
    #expect(await until { page.box.minY == box.minY })
}

@MainActor private func conversation(in view: UIView) -> ConversationCollectionView? {
    if let list = view as? ConversationCollectionView { return list }
    return view.subviews.lazy.compactMap { conversation(in: $0) }.first
}
