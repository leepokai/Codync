import SwiftUI
import Testing
import UIKit
@testable import CodyncKit
@testable import CodyncUI

/// A conversation 5,000 long, read from its end.
private struct Reader {
    var reading = ReadingBack()
    var offset: CGFloat = 5000
    var end: CGFloat = 5000

    init() { reading.move(to: offset, start: 0, end: end) }

    /// The finger moves the conversation `by`, up when less than nothing, in steps as a scroll has them.
    mutating func move(_ by: CGFloat) {
        for _ in 0..<10 {
            offset += by / 10
            reading.move(to: offset, start: 0, end: end)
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

/// Back at its first message, the list sprang back from the pull past it, and the tabs came in with that.
@Test func aListThatSpringsBackIsNotTheWayDown() {
    var reader = Reader()
    reader.move(-5060)
    reader.move(60)
    #expect(reader.reading.isOn)
    reader.move(30)
    #expect(!reader.reading.isOn)
}

@MainActor @Observable private final class Page {
    var following = true
    var readsBack = false
    var hasKeyboard = false
    /// Where its box stands on the screen.
    var box = CGRect.zero
}

private struct PageView: View {
    @Bindable var page: Page

    var body: some View {
        ConversationList(rows: (0..<40).map { i in ConversationRow("message-\(i)") { Text("Message \(i)").frame(height: 60) } },
                         following: $page.following, readsBack: $page.readsBack)
            .safeAreaInset(edge: .bottom, spacing: 0) {
                Color.clear.frame(height: 48).onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { page.box = $0 }
                    .overTabs(readsBack: $page.readsBack)
            }
            .environment(\.tabRowRoom, 38)
            .environment(\.keyboardIsUp, page.hasKeyboard)
    }
}

/// The scroll view as a finger on it has it: iOS puts none on a list in a test.
private final class FingerScroll: UIScrollView {
    override var isTracking: Bool { true }
}

@MainActor @Test func theBoxComesDownToTheTabsPlaceAndTheConversationsEndStays() async throws {
    let page = Page()
    let (storage, suite) = context()
    let accounts = AccountStore(storage: storage, cloud: nil)
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    window.rootViewController = UIHostingController(rootView: PageView(page: page).environment(accounts))
    window.makeKeyAndVisible()
    defer {
        window.isHidden = true
        accounts.retire()
        UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
    }
    window.layoutIfNeeded()
    let list = try #require(conversation(in: window))
    func atItsEnd() async -> Bool { await until { list.contentOffset.y > 0 && abs(list.contentOffset.y - list.endOffset) < 1 } }
    #expect(await atItsEnd())
    let (box, end) = (page.box, list.contentInset.bottom)

    let finger = FingerScroll()
    let told = try #require(list.delegate)
    func drag(_ by: CGFloat) {
        finger.contentOffset.y = list.contentOffset.y
        told.scrollViewWillBeginDragging?(finger)
        for _ in 0..<10 {
            // Moved with nobody's finger on it, the list would say so before the finger does.
            list.delegate = nil
            list.contentOffset.y += by / 10
            list.delegate = told
            finger.contentOffset.y = list.contentOffset.y
            told.scrollViewDidScroll?(finger)
        }
    }
    drag(-200)
    #expect(await until { page.readsBack && !page.following })
    #expect(await until { page.box.minY == box.minY + PageEnd.row })
    #expect(list.contentInset.bottom == end)

    page.following = true
    #expect(await until { !page.readsBack }, "Jump to latest")
    #expect(await until { page.box.minY == box.minY })

    #expect(await atItsEnd())
    drag(-200)
    #expect(await until { page.readsBack })
    page.hasKeyboard = true
    #expect(await until { !page.readsBack && page.box.minY == box.minY }, "a keyboard stands in the tabs' place")
}

@MainActor private func conversation(in view: UIView) -> ConversationCollectionView? {
    if let list = view as? ConversationCollectionView { return list }
    return view.subviews.lazy.compactMap { conversation(in: $0) }.first
}
