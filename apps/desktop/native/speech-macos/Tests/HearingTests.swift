import CodyncSpeech
import Foundation
import Testing
@testable import codync_speech

/// A Mac in the test's hands: what the user allows, how its model comes, and a recognizer that hears the bytes it's
/// given as text.
@MainActor private final class FakeMac {
    var allowsMicrophone = true, allowsSpeech = true
    /// How much sound its recognizer hears in one go.
    var longest = TimeInterval.infinity
    /// Its recognizer never gives the last words.
    var losesLastWords = false
    /// The model's download: its shares, then this failure, if any; `stalls` until it's cancelled.
    var download: [Double?] = [], downloadFailure: SpeechFailure?, stalls = false
    private(set) var events: [[String: Any]] = []
    private(set) var ended = false, isOpen = false
    private var heard: (@Sendable (Data, Float) -> Void)?
    private(set) var lose: (@MainActor () -> Void)?

    private(set) lazy var hearing = Hearing(
        Recognizers(
            catalog: SpeechCatalog([SpeechCatalog.Recognizer(.speechTranscriber, locales: { [Locale(identifier: "en_US")] }, match: { _ in Locale(identifier: "en_US") })]),
            allowed: { _ in await self.allowsSpeech },
            prepare: { _, downloading in try await self.prepare(downloading) },
            recognize: { [losesLastWords] _ in { Self.recognize($0, losingLast: losesLastWords) } },
            longest: { [longest] _ in longest }),
        Microphone(allowed: { self.allowsMicrophone },
                   open: { heard, onLost in (self.heard, self.lose, self.isOpen) = (heard, onLost, true) },
                   close: { self.isOpen = false }),
        write: { self.events.append($0) }, onEnd: { self.ended = true })

    private func prepare(_ downloading: @MainActor (Double?) -> Void) async throws {
        for share in download { downloading(share) }
        if stalls { try await Task.sleep(for: .seconds(60)) }
        if let downloadFailure { throw downloadFailure }
    }

    /// Each sound is a word, final once the sound ends.
    nonisolated private static func recognize(_ sound: AsyncStream<Data>, losingLast: Bool) -> AsyncThrowingStream<SpeechResult, any Error> {
        AsyncThrowingStream { results in
            Task {
                var words = ""
                for await word in sound {
                    words += (words.isEmpty ? "" : " ") + String(decoding: word, as: UTF8.self)
                    results.yield(SpeechResult(text: words, isFinal: false))
                }
                if losingLast { return }
                results.yield(SpeechResult(text: words + ".", isFinal: true))
                results.finish()
            }
        }
    }

    func say(_ words: String...) { for word in words { heard?(Data(word.utf8), 0.5) } }

    /// The events, as `type` and what comes with it, without the levels.
    var told: [String] {
        events.filter { $0["type"] as? String != "level" }.map { event in
            (["type", "engine", "language", "share", "text", "kind"].compactMap { event[$0].map { "\($0)" } }).joined(separator: " ")
        }
    }

    /// Waits (`limit` seconds at most) until the last event is `event`.
    func tells(_ event: String, within limit: Int = 2) async -> Bool {
        for _ in 0..<limit * 200 where told.last != event { try? await Task.sleep(for: .milliseconds(5)) }
        return told.last == event
    }

    func ends() async -> Bool {
        for _ in 0..<400 where !ended { try? await Task.sleep(for: .milliseconds(5)) }
        return ended
    }
}

/// The app is told the model's download, then that it's heard, then the words; stopping closes the microphone and still
/// gives the last ones.
@MainActor @Test func aDictationIsToldFromItsDownloadToItsLastWords() async {
    let mac = FakeMac()
    mac.download = [nil, 0.5]
    await mac.hearing.start(in: nil, pause: nil)
    #expect(mac.told == ["preparing speech_transcriber en-US", "preparing speech_transcriber en-US 0.5"])
    mac.say("Run")
    #expect(await mac.tells("heard Run"))
    #expect(mac.told.contains("started speech_transcriber"))
    mac.say("the", "tests")
    mac.hearing.finish()
    #expect(!mac.isOpen)
    #expect(await mac.ends())
    #expect(mac.told.last == "said Run the tests.")
}

/// Last words that never come are told, and what was heard is said without them.
@MainActor @Test func missingLastWordsAreTold() async {
    let mac = FakeMac()
    mac.losesLastWords = true
    await mac.hearing.start(in: nil, pause: nil)
    mac.say("Run", "the")
    mac.hearing.finish()
    #expect(await mac.tells("said Run the", within: 6))
    #expect(mac.told.filter { $0 == "last_words_missing" }.count == 1)
    #expect(await mac.ends())
}

/// What's said for longer than its recognizer hears in one go reaches it in more, here a word each.
@MainActor @Test func aRecognizerGetsNoMoreThanItHearsInOneGo() async {
    let mac = FakeMac()
    mac.longest = 0
    await mac.hearing.start(in: nil, pause: nil)
    mac.say("Run", "the", "tests")
    mac.hearing.finish()
    #expect(await mac.ends())
    #expect(mac.told.last == "said Run. the. tests.")
}

/// Why it can't hear reaches the app as the failure's name, once, before the microphone opens.
@MainActor @Test func whyItCantHearIsTold() async {
    let failures: [(kind: String, breaks: (FakeMac) -> Void)] = [
        ("microphone_access", { $0.allowsMicrophone = false }), ("speech_access", { $0.allowsSpeech = false }),
        ("offline", { $0.downloadFailure = .offline }), ("download", { $0.downloadFailure = .download }),
    ]
    for (kind, breaks) in failures {
        let mac = FakeMac()
        breaks(mac)
        await mac.hearing.start(in: "en-US", pause: 1)
        #expect(mac.told == ["error \(kind)"])
        #expect(mac.ended && !mac.isOpen)
    }
}

/// Only the older recognizer needs the user to allow Speech Recognition: the newer ones hear without asking.
@Test func theNewerRecognizersNeedNoSpeechRecognition() async {
    for engine in [SpeechEngine.speechTranscriber, .dictationTranscriber] {
        #expect(await Recognizers.installed.allowed(SpeechLanguage(id: "en-US", engine: engine)))
    }
}

/// A Mac without the newest model, as every one with Intel, has the older recognizer hear all of it, in goes as long as that
/// one takes: it can't install what the newer ones need, though they list languages there.
@Test(arguments: ["en-US", "zh_TW", "nl_NL"]) func aMacWithoutTheNewestModelKeepsTheOlderRecognizer(setting: String) async throws {
    let language = try #require(await Recognizers.catalog(hasNewest: false).language(setting: setting))
    #expect(language.engine == .speechRecognizer)
    #expect(Recognizers.installed.longest(language) == OlderRecognizer.longest(in: language.locale))
}

/// A microphone that's gone for good ends it.
@MainActor @Test func aLostMicrophoneEndsIt() async {
    let mac = FakeMac()
    await mac.hearing.start(in: nil, pause: nil)
    mac.lose?()
    #expect(mac.told == ["error microphone"])
    #expect(mac.ended && !mac.isOpen)
}

/// Cancelling a download ends it without a failure, and without opening the microphone.
@MainActor @Test func aCancelledDownloadJustEnds() async {
    let mac = FakeMac()
    mac.download = [0.1]
    mac.stalls = true
    let start = Task { await mac.hearing.start(in: nil, pause: nil) }
    #expect(await mac.tells("preparing speech_transcriber en-US 0.1"))
    mac.hearing.cancel()
    await start.value
    #expect(mac.told.count == 1)
    #expect(mac.ended && !mac.isOpen)
}
