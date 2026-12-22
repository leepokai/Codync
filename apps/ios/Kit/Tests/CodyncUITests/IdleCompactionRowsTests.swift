@testable import CodyncKit
import Testing
@testable import CodyncUI

@MainActor struct IdleCompactionRowsTests {
    /// Codex's: sure for half an hour, surely gone after a day.
    private let advice = IdleAdvice(
        time: .init(text: "25 minutes", reason: "Kept for 30", past: [.init(minutes: 31, note: "Maybe"), .init(minutes: 1440, note: "Gone")]),
        size: .init(tokens: 100_000, reason: "Pays off", under: .init(tokens: 100_000, note: "Too small")),
        minutes: .init(min: 5, max: 1440, presets: [30, 60, 120]))
    private let sizes = TokenRange(min: 50_000, max: 960_000, step: 10_000, presets: [50_000, 100_000])

    private func rows(time: IdleChoice = .recommended, size: IdleChoice = .recommended, sizes: TokenRange?,
                      picked: @escaping (IdleChoice) -> Void = { _ in }) -> [MenuItem] {
        IdleCompactionRows(advice: advice, sizes: sizes, time: time, size: size, setTime: picked, setSize: picked, typeTime: {}, typeSize: {}).items
    }

    @Test func eachRowShowsItsValueAndSaysWhatAListedOneCostsBeforeItIsPicked() {
        let shown = rows(time: .own(60), sizes: sizes)
        #expect(shown.map(\.title) == ["Idle time", "Chat size"])
        #expect(shown.map(\.detail) == ["1 hour · Maybe", "Recommended · 100K"])
        #expect(shown[0].submenu.map(\.title) == ["Recommended · 25 minutes", "30 minutes", "Maybe", "1 hour", "2 hours", "Custom time…"])
        #expect(shown[0].submenu.filter { $0.selected == true }.map(\.title) == ["1 hour"])
        #expect(shown[0].submenu.filter { !$0.enabled }.map(\.title) == ["Maybe"], "a line, not a choice")
        #expect(shown[1].submenu.map(\.title) == ["Recommended · 100K", "50K", "100K", "Custom size…"])
        #expect(shown[1].submenu.map(\.detail) == ["Pays off", "Too small", nil, nil])
        #expect(shown[1].submenu.filter { $0.selected == true }.map(\.title) == ["Recommended · 100K"])
    }

    @Test func oneThatIsNotListedIsACustomOne() {
        let shown = rows(time: .own(45), size: .own(130_000), sizes: sizes)
        #expect(shown.map { $0.submenu.filter { $0.selected == true }.map(\.title) } == [["Custom time…"], ["Custom size…"]])
    }

    @Test func pickingTheRecommendedOneClearsTheUsersOwn() {
        var picked: [IdleChoice] = []
        let shown = rows(time: .own(45), size: .own(130_000), sizes: sizes) { picked.append($0) }
        shown.forEach { $0.submenu[0].action() }
        shown[0].submenu[1].action()
        #expect(picked == [.recommended, .recommended, .own(30)])
    }

    @Test func sizesWaitForTheWindowTimesDoNot() {
        let shown = rows(sizes: nil)
        #expect(shown[0].submenu.count == 6)
        #expect(shown[1].submenu.map(\.title) == ["Recommended · 100K", "Sizes show after the bot's next reply"])
    }
}
