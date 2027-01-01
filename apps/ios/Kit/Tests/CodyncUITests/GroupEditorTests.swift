import SwiftUI
import Testing
import UIKit
@testable import CodyncKit
@testable import CodyncUI

/// A group's form in a window, over the computer that has the group, or has only its bot where the group is a new one.
@MainActor private final class GroupForm {
    let remote = FakeRemote(.ready(.direct))
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    private let store: BotStore
    private let suite: String

    init(name: String? = nil) async throws {
        let (storage, suite) = context()
        self.suite = suite
        store = BotStore(computer: randomComputer("Mac"), storage: storage) { [remote] _ in remote }
        store.setActive(true)
        #expect(await until { await self.remote.subscribed })
        await remote.emit(botEvent("r", name: "Reviewer", rev: 1))
        if let name { await remote.emit(#"{"type":"bot","bot":{"id":"g","kind":"group","name":"\#(name)","rev":2,"members":["r"]}}"#) }
        #expect(await until { self.store.bot(name == nil ? "r" : "g") != nil })
        let group = store.bot("g")
        window.rootViewController = UIHostingController(rootView: NavigationStack {
            if let group { GroupEditorView(group: group) } else { NewGroupView(stores: [store]) }
        }.environment(store))
        window.makeKeyAndVisible()
        #expect(await until { self.window.firstTextView?.text == name ?? "" })
    }

    /// The name's field, the first on the page, with the cursor at its end.
    func name() throws -> UITextView {
        let field = try #require(window.firstTextView)
        field.becomeFirstResponder()
        field.selectedRange = NSRange(location: field.text.utf16.count, length: 0)
        return field
    }

    func close() {
        window.isHidden = true
        store.retire()
        UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
    }
}

@MainActor @Suite(.serialized) struct GroupEditorTests {
    @Test(arguments: [
        "Release coordination for both phones and the desktop: versions, notes, screenshots and who answers what",
        "每週發布協調：手機與桌面版的版本、更新說明、截圖與翻譯，還有誰在哪一天確認哪一件事，以及遇到問題時要先問誰、在哪裡問",
    ])
    func aLongNameIsReadWhole(name: String) async throws {
        let form = try await GroupForm(name: name)
        defer { form.close() }
        let field = try form.name()
        let whole = field.sizeThatFits(CGSize(width: field.bounds.width, height: .greatestFiniteMagnitude)).height
        #expect(whole > 2 * (field.font?.lineHeight ?? 0), "it takes several lines")
        #expect(await until { field.bounds.height >= whole.rounded(.down) })
    }

    @Test func aReturnTypedInTheNameEndsTheTyping() async throws {
        let form = try await GroupForm(name: "Sprint planning")
        defer { form.close() }
        let field = try form.name()
        #expect(await until { field.isFirstResponder })
        field.insertText("\n")
        #expect(await until { !field.isFirstResponder })
        #expect(field.text == "Sprint planning")
    }

    @Test func aNamePastedWithLineBreaksStaysOnOneLine() async throws {
        let form = try await GroupForm(name: "Sprint")
        defer { form.close() }
        let field = try form.name()
        field.insertText(" planning\nfor May")
        #expect(await until { field.text == "Sprint planning for May" })
        #expect(field.isFirstResponder)
    }
}

@MainActor @Suite(.serialized) struct NewGroupTests {
    /// The bots are picked first, and a keyboard would stand over them.
    @Test func theKeyboardWaitsForATapOnTheName() async throws {
        let form = try await GroupForm()
        defer { form.close() }
        #expect(await !until(1) { form.window.firstTextView?.isFirstResponder == true })
        let field = try form.name()
        // The line break goes once the form has taken the name in, so the Return after it is an edit of its own.
        field.insertText("Sprint\n")
        #expect(await until { field.text == "Sprint" })
        field.insertText("\n")
        #expect(await until { !field.isFirstResponder })
        #expect(field.text == "Sprint", "Return ends the typing and creates nothing")
        #expect(await !form.remote.calls.contains("createBot"))
    }
}

/// The rows a group's page shares with a new group's form, as wide as on a phone of 375 points.
@MainActor struct GroupRowTests {
    private func height(_ row: some View, _ size: DynamicTypeSize) -> CGFloat {
        UIHostingController(rootView: row.dynamicTypeSize(size)).sizeThatFits(in: CGSize(width: 303, height: 3000)).height
    }

    /// Two that begin alike differ in what a single line would cut.
    @Test(arguments: [DynamicTypeSize.large, .accessibility5]) func aLongNameTakesTheLinesItNeeds(size: DynamicTypeSize) throws {
        let long = "Release coordination for both phones and the desktop"
        let bot = { (name: String) in try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"r","name":"\#(name)"}"#.utf8)) }
        #expect(try height(MemberRow(bot: bot(long)) {}, size) > height(MemberRow(bot: bot("Scout")) {}, size))
        #expect(height(CandidatesHeading(computer: long, cloud: false), size) > height(CandidatesHeading(computer: "mini", cloud: false), size))
    }

    @Test func aComputersNameKeepsRoomForItsNoteButInALargeText() {
        let heading = { (note: String?, away: Bool, size: DynamicTypeSize) in
            height(CandidatesHeading(computer: "book", cloud: false, note: note, away: away), size)
        }
        let note = "Asked once book is back"
        #expect(heading(note, false, .xxxLarge) == heading(note, true, .xxxLarge), "no row moves as it comes")
        #expect(heading(note, false, .accessibility1) == heading(nil, false, .accessibility1), "nothing stands empty")
        #expect(heading(note, true, .accessibility1) > heading(nil, false, .accessibility1))
    }
}
