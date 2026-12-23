import SwiftUI
import Testing
@testable import CodyncKit
@testable import CodyncUI

@MainActor @Suite struct PermissionCardTests {
    private let options = [
        PermissionOption(optionId: "once", name: "Yes", kind: "allow_once"),
        PermissionOption(optionId: "session", name: " Always allow `create_issue` ", kind: "allow_always"),
        PermissionOption(optionId: "forever", name: "Always allow for all sessions", kind: "allow_always"),
        PermissionOption(optionId: "deny", name: "No", kind: "reject_once"),
        PermissionOption(optionId: "never", name: "   ", kind: "reject_always"),
    ]

    private func answered(_ selected: String, status: String = "answered") -> EntryData {
        var data = EntryData()
        data.status = status
        data.selected = selected
        data.options = options
        return data
    }

    private func entry(_ data: EntryData) -> Entry {
        Entry(id: "p", seq: 1, botId: "b1", rev: 1, kind: "permission", turn: 1, data: data, createdAt: 0, updatedAt: 0)
    }

    @Test func optionsReadAsTheAgentNamedThem() {
        #expect(options.map(Request.optionLabel) == [
            "Yes", "Always allow `create_issue`", "Always allow for all sessions", "No", L10n.tr("Never"),
        ])
    }

    @Test func settledCardShowsTheChosenOptionsName() {
        #expect(Request.outcome(answered("session")) == "Always allow `create_issue`")
        #expect(Request.outcome(answered("once")) == "Yes")
        #expect(Request.outcome(answered("never")) == L10n.tr("Never allowed"))
        #expect(Request.outcome(answered("gone")) == L10n.tr("Answered"))
    }

    /// Codync's own kind: the name the host sends is for apps that don't know it.
    @Test func aNetworkCardReadsInTheAppsWords() {
        let conversation = PermissionOption(optionId: "conversation", name: "As named", kind: "allow_conversation")
        #expect(Request.optionLabel(conversation) == L10n.tr("Allow for this conversation"))
        var data = answered("conversation")
        data.options = [conversation]
        data.network = NetworkRequest(host: "registry.npmjs.org", bot: "Shop")
        #expect(Request.outcome(data) == L10n.tr("Allowed for this conversation"))
        #expect(Request.words(data).name == L10n.fill(L10n.tr("Connect to {host}"), ["host": "registry.npmjs.org"]))
    }

    /// The scroll views `view` draws at the phone's width, top to bottom, laid out.
    private func scrolls(_ view: some View) -> [UIScrollView] {
        let host = UIHostingController(rootView: view.frame(width: 344))
        // A box at the top of the bare window would reach under the status bar.
        host.safeAreaRegions = []
        let size = host.sizeThatFits(in: CGSize(width: 344, height: CGFloat.greatestFiniteMagnitude))
        let window = UIWindow(frame: CGRect(origin: .zero, size: size))
        window.rootViewController = host
        window.isHidden = false
        host.view.frame = window.bounds
        host.view.layoutIfNeeded()
        func all(_ view: UIView) -> [UIScrollView] {
            view.subviews.flatMap { ($0 as? UIScrollView).map { [$0] } ?? all($0) }
        }
        return all(host.view).sorted { $0.convert(CGPoint.zero, to: nil).y < $1.convert(CGPoint.zero, to: nil).y }
    }

    /// A command's box takes its own height: beside arguments long enough to wrap it stood empty above and below its
    /// words, and the arguments were cut to one line each.
    @Test func aCommandsBoxIsAsTallAsItsWordsBesideLongArguments() throws {
        let command = "python3 -B /srv/sample/tools/release/watch_gate.py --pr 214 --repo sample/app --interval 60 --log /srv/sample/.work/gate.log"
        let boxes = scrolls(VStack(alignment: .leading, spacing: 6) {
            CodeBox(text: command)
            ToolParams(params: [("log", command), ("summary", "Restart the final gate watch for the release and say what is left")])
        })
        try #require(boxes.count == 2)
        for box in boxes {
            #expect(abs(box.frame.height - box.contentSize.height) < 1, "all of it shows, with no room to spare: \(box.frame.height) for \(box.contentSize.height)")
            #expect(box.contentSize.width <= box.frame.width + 1, "nothing runs out sideways")
        }
        #expect(boxes[0].frame.height > 40, "the command wraps")
        let gap = boxes[1].convert(CGPoint.zero, to: nil).y - boxes[0].convert(CGPoint.zero, to: nil).y - boxes[0].frame.height
        #expect(abs(gap - 6) < 1, "the arguments come right under it: \(gap)")
    }

    /// Past the limit a box scrolls through all it holds, a change's last line too.
    @Test func aLongCommandAndALongChangeScrollToTheirEnd() throws {
        let lines = (1 ... 120).map { "+line \($0)" }.joined(separator: "\n")
        let diff = try JSONDecoder().decode(FileDiff.self, from: Data(#"{"path": "a.txt", "added": 120, "removed": 0, "isNew": true, "startLine": 1, "patch": ""}"#.utf8))
        var long = diff
        long.patch = lines
        for box in [scrolls(CodeBox(text: lines)), scrolls(DiffView(diff: long))].compactMap(\.first) {
            #expect(abs(box.frame.height - WholeBoxLayout.limit) < 1, "\(box.frame.height)")
            #expect(box.contentSize.height > 1200, "120 lines, none left out")
        }
        #expect(String(DiffView.colored(lines).characters) == lines)
    }

    /// A card's title shows unless it only says the command again.
    @Test func aTitleThatRepeatsTheCommandDoesntShow() {
        var data = EntryData()
        data.title = "`ls -la`"
        #expect(Request.ownTitle(data) == "ls -la")
        data.command = "ls -la"
        #expect(Request.ownTitle(data) == nil)
        data.title = "List the folder"
        #expect(Request.ownTitle(data) == "List the folder")
    }

    @Test func settledRunsFoldOnlyForTheSameNamedOption() {
        #expect(Request.ending(entry(answered("session"))) == Request.ending(entry(answered("session"))))
        #expect(Request.ending(entry(answered("session"))) != Request.ending(entry(answered("forever"))))
        #expect(Request.ending(entry(answered("session", status: "pending"))) == nil)
    }

    @Test func aCardAskedAgainDoesntFoldWithAPlainlyExpiredOne() {
        var expired = EntryData()
        expired.status = "expired"
        var again = expired
        again.askedAgain = true
        #expect(Request.ending(entry(again)) != Request.ending(entry(expired)))
        #expect(Request.outcome(again) == L10n.tr("Asked again below"))
    }
}
