import Foundation
import Testing
@testable import CodyncSpeech

/// A recognizer in the test's hands: each recognition the listener starts, with its sound and the results to report.
@MainActor private final class FakeRecognizer {
    @MainActor final class Recognition {
        let results: AsyncThrowingStream<SpeechResult, any Error>.Continuation
        /// Bytes of sound it got, and whether the sound ended.
        private(set) var bytes = 0
        private(set) var soundEnded = false

        init(_ sound: AsyncStream<Data>, _ results: AsyncThrowingStream<SpeechResult, any Error>.Continuation) {
            self.results = results
            Task {
                for await pcm in sound { bytes += pcm.count }
                soundEnded = true
            }
        }

        func draft(_ text: String) { results.yield(SpeechResult(text: text, isFinal: false)) }
        func final(_ text: String) { results.yield(SpeechResult(text: text, isFinal: true)) }
        func stop(_ error: (any Error)? = nil) { results.finish(throwing: error) }
    }

    private(set) var recognitions: [Recognition] = []

    var recognize: SpeechListener.Recognize {
        { sound in
            AsyncThrowingStream { results in
                MainActor.assumeIsolated { self.recognitions.append(Recognition(sound, results)) }
            }
        }
    }

    /// The `count`th recognition, once the listener starts it.
    func recognition(_ count: Int) async throws -> Recognition {
        #expect(await until { self.recognitions.count >= count })
        return try #require(recognitions.count >= count ? recognitions[count - 1] : nil)
    }
}

/// A listener on a fake recognizer, and what it told its client. Sound comes in eighths of a second.
@MainActor private final class Client {
    let recognizer = FakeRecognizer()
    private(set) var events: [SpeechListener.Event] = []
    private(set) var listener: SpeechListener!

    init(script: SpeechScript? = nil, longest: TimeInterval = .infinity, pause: TimeInterval? = nil) {
        let language = SpeechLanguage(id: "en-US", engine: .speechTranscriber, locale: Locale(identifier: "en_US"), script: script)
        listener = SpeechListener(language, recognize: recognizer.recognize, longest: longest, pause: { pause }) { [weak self] in
            self?.events.append($0)
        }
    }

    func hear(_ level: Float, _ seconds: TimeInterval) {
        for _ in 0..<Int(seconds * 8) { listener.hear(Data(count: MicTap.bytesPerSecond / 8), level: level) }
    }

    /// Seconds of sound the listener has taken in.
    var heard: TimeInterval { Double(events.count { if case .level = $0 { true } else { false } }) / 8 }
    /// What's shown now, and every stretch that was said.
    var shown: String? { events.compactMap { if case .heard(let text) = $0 { text } else { nil } }.last }
    var said: [String] { events.compactMap { if case .said(let text) = $0 { text } else { nil } } }
    /// How often it told that last words never came.
    var missed: Int { events.count { $0 == .lastWordsMissing } }
}

/// Polls until `condition` holds, `limit` seconds at most.
@MainActor private func until(_ limit: Int = 2, _ condition: () -> Bool) async -> Bool {
    for _ in 0..<limit * 200 where !condition() { try? await Task.sleep(for: .milliseconds(5)) }
    return condition()
}

/// A draft gives way to the next result, final words stay, and stopping waits for the last of them: nothing twice,
/// nothing lost.
@MainActor @Test func draftsGiveWayAndFinalWordsStay() async throws {
    let client = Client()
    client.hear(0.5, 1)
    let recognition = try await client.recognizer.recognition(1)
    recognition.draft("I fix")
    recognition.draft("I fixed the parser")
    recognition.final("I fixed the parser.")
    recognition.draft(" Now run")
    #expect(await until { client.shown == "I fixed the parser. Now run" })
    #expect(client.said.isEmpty)

    let finishing = Task { await client.listener.finish() }
    #expect(await until { recognition.soundEnded })
    recognition.final(" Now run the tests.")
    recognition.stop()
    await finishing.value
    #expect(client.said == ["I fixed the parser. Now run the tests."])
}

/// Words go after what was typed or said before them, with a space where there is none.
@Test func wordsGoAfterTheOnesBefore() {
    #expect("".joined(with: "hello") == "hello")
    #expect("Fix the bug".joined(with: "in the parser") == "Fix the bug in the parser")
    #expect("Fix the bug\n".joined(with: "now") == "Fix the bug\nnow")
    #expect("Fix the bug".joined(with: "") == "Fix the bug")
}

/// A sentence that's cut for the recognizer goes on as the recognizer itself writes it: in Chinese and Japanese, also beside
/// English words, without a space.
@Test(arguments: [("Run the tests", "and the build", "Run the tests and the build"), ("테스트를 다시", "실행해 줘", "테스트를 다시 실행해 줘"),
                  ("還有沒有什麼事情沒做完", "如果有不清楚的地方", "還有沒有什麼事情沒做完如果有不清楚的地方"),
                  ("テストをもう一度", "実行してください", "テストをもう一度実行してください"), ("頁面也要跟著變。", "API", "頁面也要跟著變。API"),
                  ("用Python", "寫一個Script", "用Python寫一個Script"), ("", "你好", "你好"), ("你好", "", "你好")])
func aCutSentenceGoesOnAsItsLanguageIsWritten(before: String, after: String, whole: String) {
    #expect(before.continued(with: after) == whole)
}

/// The pill shows a recording only once the microphone gives sound, so nothing is said to a microphone still opening.
@MainActor @Test func listeningStartsWithTheFirstSound() async throws {
    let client = Client()
    _ = try await client.recognizer.recognition(1)
    #expect(client.events.isEmpty)
    client.hear(0.25, 0.25)
    #expect(await until { client.events == [.started, .level(0.25), .level(0.25)] })
}

/// On a call a pause sends what was said, and the sound that comes while its last words settle goes to the next
/// sentence.
@MainActor @Test func aPauseEndsASentenceAndLosesNoSound() async throws {
    let client = Client(pause: 1)
    client.hear(0, 0.25)
    client.hear(0.5, 0.75)
    let first = try await client.recognizer.recognition(1)
    #expect(await until { first.bytes == MicTap.bytesPerSecond })
    first.draft("Run the test")
    #expect(await until { client.shown == "Run the test" })
    client.hear(0, 1)
    #expect(await until { first.soundEnded })
    client.hear(0.5, 2)
    #expect(client.recognizer.recognitions.count == 1)
    first.final("Run the tests.")
    first.stop()

    let second = try await client.recognizer.recognition(2)
    #expect(client.said == ["Run the tests."])
    #expect(await until { second.bytes == MicTap.bytesPerSecond * 2 })
    #expect(first.bytes == MicTap.bytesPerSecond * 2)
    second.draft("And the build")
    #expect(await until { client.shown == "And the build" })
}

/// What's too long for the recognizer (Apple's servers hear a minute in one go) is heard in more of them, cut at a quiet
/// moment where there is one: no sound is lost, and it stays one text, in Chinese without a space at the cut.
@MainActor @Test(arguments: [(voice: 7.0, cut: 7.25, words: ["Run the tests", "and the build", "Run the tests and the build"]),
                             (voice: 13, cut: 12, words: ["請把所有的測試", "重新跑一次", "請把所有的測試重新跑一次"])])
func aLongDictationIsHeardInMoreGoes(voice: TimeInterval, cut: TimeInterval, words: [String]) async throws {
    let client = Client(longest: 12)
    client.hear(0, 0.25)
    client.hear(0.5, voice - 0.25)
    client.hear(0, 0.25)
    let first = try await client.recognizer.recognition(1)
    first.draft(String(words[0].dropLast()))
    #expect(await until { first.soundEnded })
    client.hear(0.5, 1)
    #expect(client.recognizer.recognitions.count == 1)
    first.final(words[0])
    first.stop()

    let second = try await client.recognizer.recognition(2)
    second.draft(words[1])
    #expect(await until { client.shown == words[2] })
    #expect(client.said.isEmpty)
    let finishing = Task { await client.listener.finish() }
    #expect(await until { second.soundEnded })
    second.final(words[1] + ".")
    second.stop()
    await finishing.value
    #expect(client.said == [words[2] + "."])
    #expect(first.bytes == Int(cut * Double(MicTap.bytesPerSecond)))
    #expect(first.bytes + second.bytes == Int((voice + 1.25) * Double(MicTap.bytesPerSecond)))
}

/// On a call, a sentence cut for the recognizer is still one message, sent after its pause.
@MainActor @Test func aLongSentenceOnACallStaysOneMessage() async throws {
    let client = Client(longest: 12, pause: 1)
    client.hear(0, 0.25)
    client.hear(0.5, 12)
    let first = try await client.recognizer.recognition(1)
    #expect(await until { first.soundEnded })
    first.draft("Run the tests")
    first.stop()
    let second = try await client.recognizer.recognition(2)
    second.draft("and the build")
    #expect(await until { client.shown == "Run the tests and the build" })
    client.hear(0, 1)
    #expect(await until { second.soundEnded })
    second.stop()
    #expect(await until { client.said == ["Run the tests and the build"] })
    try await client.recognizer.recognition(3).draft("Thanks")
    #expect(await until { client.shown == "Thanks" })
}

/// Words that come only after their long sentence is over are still its own: the next one, being said, isn't over yet.
@MainActor @Test func lateWordsOfALongSentenceDontEndTheNextOne() async throws {
    let client = Client(longest: 12, pause: 1)
    client.hear(0, 0.25)
    client.hear(0.5, 12)
    let first = try await client.recognizer.recognition(1)
    #expect(await until { first.soundEnded })
    first.draft("Run the tests")
    #expect(await until { client.shown == "Run the tests" })
    client.hear(0, 1)
    client.hear(0.5, 0.5)
    #expect(await until { client.heard == 13.75 })
    first.draft("Run the tests and the")
    #expect(await until { client.shown == "Run the tests and the" })
    client.hear(0, 1)
    first.stop()
    let second = try await client.recognizer.recognition(2)
    second.draft("build")
    second.stop()
    #expect(await until { client.said == ["Run the tests and the build"] })
    let third = try await client.recognizer.recognition(3)
    #expect(await until { third.bytes == MicTap.bytesPerSecond * 3 / 2 })
    #expect(!third.soundEnded)
}

/// A recognizer that ends by itself (the system's, after a while or an error) keeps its words, and another goes on.
@MainActor @Test(arguments: [nil, CancellationError()] as [(any Error)?])
func anotherRecognitionGoesOnAfterTheWords(error: (any Error)?) async throws {
    let client = Client()
    client.hear(0.5, 1)
    let first = try await client.recognizer.recognition(1)
    first.draft("Fix the bug")
    first.stop(error)
    let second = try await client.recognizer.recognition(2)
    second.draft("in the parser")
    #expect(await until { client.shown == "Fix the bug in the parser" })
    second.stop()
    _ = try await client.recognizer.recognition(3)
    client.recognizer.recognitions[2].stop()
    #expect(client.said.isEmpty && !client.events.contains(.failed(.recognition)))
}

/// A recognizer that keeps stopping right away without a word is broken: the client hears so once, and nothing after.
@MainActor @Test func threeRecognitionsThatStopRightAwayGiveUp() async throws {
    let client = Client()
    for count in 1...3 { try await client.recognizer.recognition(count).stop() }
    #expect(await until { client.events == [.failed(.recognition)] })
    client.hear(0.5, 1)
    await client.listener.finish()
    #expect(client.events == [.failed(.recognition)])
    #expect(client.recognizer.recognitions.count == 3)
}

/// A recognizer that says why it can't go on isn't asked again.
@MainActor @Test func aRecognizersOwnReasonEndsIt() async throws {
    let client = Client()
    try await client.recognizer.recognition(1).stop(SpeechFailure.language)
    #expect(await until { client.events == [.failed(.language)] })
    await client.listener.finish()
    #expect(client.recognizer.recognitions.count == 1)
}

/// Silence can end in a lone mark: that's nothing said.
@MainActor @Test func aLoneMarkIsNothingSaid() async throws {
    let client = Client(script: .traditionalChinese)
    client.hear(0, 1)
    let recognition = try await client.recognizer.recognition(1)
    recognition.final("。")
    recognition.stop()
    await client.listener.finish()
    #expect(client.shown == nil && client.said.isEmpty)
}

/// The recognizer's Simplified Chinese is shown as Traditional, drafts too, over the joined text.
@MainActor @Test func chineseIsShownInTheUsersScript() async throws {
    let client = Client(script: .traditionalChinese)
    client.hear(0.5, 1)
    let recognition = try await client.recognizer.recognition(1)
    recognition.final("帮我看一下这个")
    recognition.draft("头发")
    #expect(await until { client.shown == "幫我看一下這個頭髮" })
}

/// A recognizer that never gives its last words is cut off, with what it had, and the client hears so.
@MainActor @Test func stoppingNeverWaitsForever() async throws {
    let client = Client()
    client.hear(0.5, 1)
    let recognition = try await client.recognizer.recognition(1)
    recognition.draft("Run the tests")
    #expect(await until { client.shown != nil })
    await client.listener.finish()
    #expect(client.said == ["Run the tests"])
    #expect(client.missed == 1)
}

/// Where nothing was said, no words are missing: also after a cut, whose words are whole.
@MainActor @Test func silenceMissesNoWords() async throws {
    let client = Client(longest: 12)
    client.hear(0, 0.25)
    client.hear(0.5, 11.75)
    let first = try await client.recognizer.recognition(1)
    #expect(await until { first.soundEnded })
    first.final("Run the tests.")
    first.stop()
    _ = try await client.recognizer.recognition(2)
    client.hear(0, 1)
    await client.listener.finish()
    #expect(client.said == ["Run the tests."])
    #expect(client.missed == 0)
}

/// On a call too: a sentence whose last words never come (the network went) is said with what it had, and the next one is
/// heard.
@MainActor @Test func aSentenceNeverWaitsForeverForItsLastWords() async throws {
    let client = Client(pause: 1)
    client.hear(0, 0.25)
    client.hear(0.5, 0.75)
    let first = try await client.recognizer.recognition(1)
    first.draft("Run the tests")
    #expect(await until { client.shown == "Run the tests" })
    client.hear(0, 1)
    #expect(await until { first.soundEnded })
    client.hear(0.5, 1)
    #expect(await until(6) { client.said == ["Run the tests"] })
    let second = try await client.recognizer.recognition(2)
    second.draft("And the build")
    #expect(await until { client.shown == "And the build" })
    #expect(client.missed == 1)
}

/// Last words that come slowly are waited for, as long as something comes: Apple's servers send all the words again once the
/// network is back, and half of those would be fewer than were heard.
@MainActor @Test func lastWordsMayComeSlowly() async throws {
    let client = Client()
    client.hear(0.5, 1)
    let recognition = try await client.recognizer.recognition(1)
    recognition.draft("Run the tests")
    let finishing = Task { await client.listener.finish() }
    #expect(await until { recognition.soundEnded })
    for draft in ["Run", "Run the tests again"] {
        try await Task.sleep(for: .seconds(1.6))
        recognition.draft(draft)
    }
    recognition.final("Run the tests again, please.")
    recognition.stop()
    await finishing.value
    #expect(client.said == ["Run the tests again, please."])
    #expect(client.missed == 0)
}

/// A sentence said while the last words of the one before came slowly has as long for its own.
@MainActor @Test func aSentenceThatWaitedItsTurnIsHeard() async throws {
    let client = Client(pause: 1)
    client.hear(0, 0.25)
    client.hear(0.5, 0.75)
    let first = try await client.recognizer.recognition(1)
    first.draft("Run")
    #expect(await until { client.shown == "Run" })
    client.hear(0, 1)
    client.hear(0.5, 1)
    let finishing = Task { await client.listener.finish() }
    #expect(await until { first.soundEnded })
    for draft in ["Run the", "Run the tests"] {
        try await Task.sleep(for: .seconds(1.6))
        first.draft(draft)
    }
    first.final("Run the tests.")
    first.stop()
    let second = try await client.recognizer.recognition(2)
    try await Task.sleep(for: .seconds(0.2))
    second.final("And the build.")
    second.stop()
    await finishing.value
    #expect(client.said == ["Run the tests.", "And the build."])
    #expect(client.missed == 0)
}

/// A cancelled listener says nothing more: a reply is being read aloud, or another chat opened.
@MainActor @Test func cancellingDropsTheWordsOnTheirWay() async throws {
    let client = Client()
    client.hear(0.5, 1)
    let recognition = try await client.recognizer.recognition(1)
    recognition.draft("Run")
    #expect(await until { client.shown == "Run" })
    let before = client.events
    client.listener.cancel()
    recognition.final("Run the tests.")
    recognition.stop()
    client.hear(0.5, 1)
    await client.listener.finish()
    #expect(client.events == before)
}
