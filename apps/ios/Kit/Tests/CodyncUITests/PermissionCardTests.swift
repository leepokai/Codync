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

    private func permission(_ n: Int, _ data: EntryData) -> Entry {
        Entry(id: "p\(n)", seq: Int64(n), botId: "b1", rev: 1, kind: "permission", turn: 1, data: data, createdAt: Int64(n), updatedAt: Int64(n))
    }

    private func ran(_ selected: String = "once", _ change: (inout EntryData) -> Void = { _ in }) -> EntryData {
        var data = answered(selected)
        data.command = "npm test"
        change(&data)
        return data
    }

    /// Requests fold only while nothing stands between them, however each ended; one that still waits stays a card.
    @Test func onlyNeighbouringSettledRequestsFold() {
        var words = EntryData()
        words.text = "Done"
        words.final = true
        let reply = Entry(id: "a", seq: 3, botId: "b1", rev: 1, kind: "agent", turn: 1, data: words, createdAt: 3, updatedAt: 3)
        let items = ChatItem.build([permission(1, ran()), permission(2, ran("deny")), reply, permission(4, ran()), permission(5, answered("", status: "pending"))])
        let runs = items.compactMap { item -> [String]? in if case .requests(let run) = item.kind { run.map(\.id) } else { nil } }
        #expect(runs == [["p1", "p2"]])
        #expect(items.map(\.id).suffix(3) == ["a", "p4", "p5"])
    }

    @Test func aRunSaysHowManyRanAndWhatStandsOut() {
        func words(_ all: EntryData...) -> [String] {
            let run = Request.run(all.enumerated().map { permission($0, $1) })
            return [run.title] + run.ends.map(\.text)
        }
        func fill(_ text: String, _ count: Int) -> String { L10n.fill(L10n.tr(text), ["count": "\(count)"]) }
        #expect(words(ran(), ran()) == [fill("Ran {count} commands", 2)])
        #expect(words(ran(), ran { $0.failed = true }, ran("deny"), ran("never")) == [fill("Ran {count} commands", 2), fill("{count} failed", 1), fill("{count} denied", 2)])
        #expect(words(ran(), ran("deny")) == [L10n.tr("Ran 1 command"), fill("{count} denied", 1)])
        #expect(words(ran(), ran { $0.command = nil }) == [fill("Used {count} tools", 2)])
        #expect(words(ran { $0.status = "expired" }, ran { $0.status = "cancelled" }) == [fill("{count} tool requests", 2), fill("{count} cancelled", 1), fill("{count} expired", 1)])
    }

    @Test func aRequestsOwnTextThatIsTheAgentsNoteShowsOnce() {
        let text = { (detail: String, kind: String) in
            Request.text(ran { $0.detail = detail; $0.summary = RequestSummary(kind: kind, text: "Run the tests") })
        }
        #expect(text("Run the tests", "note") == nil)
        #expect(text("It needs the network", "note") == "It needs the network")
        #expect(text("Run the tests", "code") == "Run the tests")
    }

    @Test func theHostsSentencesReadInTheAppsLanguageHoweverFewTheirWords() {
        let inChinese = { (text: String) in Request.sentence(text) { L10n.tr($0, preference: .zh) } }
        #expect(["Edit notes.md", "Read docs.example.com", "Delete notes.md", "Change 3 files"].map(inChinese)
            == ["编辑 notes.md", "读取 docs.example.com", "删除 notes.md", "改了 3 个文件"])
    }

    @Test func aRequestSaysWhatItDidAndStandsOutOnlyWhenItIsntAllowedOnceAndDone() {
        #expect(Request.state(ran()) == nil)
        #expect(Request.state(ran { $0.failed = true }) == .failed)
        #expect(Request.state(ran("session")) == .always)
        #expect(Request.state(ran("deny")) == .denied)
        #expect(Request.words(ran { $0.summary = RequestSummary(kind: "note", text: "Run the tests") }).name == "Run the tests")
        #expect(Request.words(ran { $0.summary = RequestSummary(kind: "phrase", text: "Edit notes.md") }).name == Request.sentence("Edit notes.md"))
        #expect(Request.words(ran { $0.summary = RequestSummary(kind: "code", text: "npm test") }).literal)
        #expect(Request.words(ran { $0.title = "`ls -la`" }).name == "ls -la")
    }

    @Test func anOpenedRequestSaysHowFarItsAnswerReaches() {
        #expect(Request.ending(ran()) == L10n.tr("Allowed"))
        #expect(Request.ending(ran("deny")) == L10n.tr("Denied"))
        #expect(Request.ending(ran("session")) == "Always allow `create_issue`")
        #expect(Request.ending(ran { $0.status = "expired" }) == L10n.tr("Expired"))
        #expect(Request.ending(ran { $0.status = "expired"; $0.askedAgain = true }) == L10n.tr("Asked again below"))
    }
}
