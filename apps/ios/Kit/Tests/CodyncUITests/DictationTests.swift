import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// A provider's recording goes out in 20 s pieces that cover every byte in order; a tail under
/// half a second (noise a model would invent words for) stays with the piece before.
@Test @MainActor func dictationPiecesCoverTheRecording() {
    let piece = Dictation.pieceBytes, min = Dictation.minBytes
    #expect(Dictation.pieces(of: piece / 2) == [0..<piece / 2])
    #expect(Dictation.pieces(of: piece * 2) == [0..<piece, piece..<piece * 2])
    #expect(Dictation.pieces(of: piece * 2 + min) == [0..<piece, piece..<piece * 2, piece * 2..<piece * 2 + min])
    #expect(Dictation.pieces(of: piece + min - 1) == [0..<piece + min - 1])
    #expect(Dictation.pieces(of: piece * 2 + 2) == [0..<piece, piece..<piece * 2 + 2])
}

/// A provider's network call that the test answers when it chooses.
@MainActor private final class Pending<Value: Sendable> {
    private var waiting: CheckedContinuation<Value, any Error>?
    private(set) var calls = 0
    /// Calls that have had their answer.
    private(set) var returned = 0

    func call() async throws -> Value {
        calls += 1
        defer { returned += 1 }
        return try await withCheckedThrowingContinuation { waiting = $0 }
    }

    /// Whether the call is waiting for its answer (2 s at most).
    func asked() async -> Bool {
        await until { self.waiting != nil }
    }

    func answer(_ value: Value) {
        waiting?.resume(returning: value)
        waiting = nil
    }

    func fail(_ error: any Error) {
        waiting?.resume(throwing: error)
        waiting = nil
    }
}

/// The test's clock, and what dictation reported: its late first sounds, and how each ended.
@MainActor private final class Late {
    var now = Date(timeIntervalSince1970: 0)
    var reported: [Int] = []
    var ended: [AnalyticsEvent.DictationEnd] = []
}

/// The phone's microphone, hearing what the test plays it.
@MainActor private final class Mic {
    /// Where the open microphone's audio goes; nil until it's opened.
    var heard: (@Sendable (Data, Float) -> Void)?
}

private struct Offline: LocalizedError {
    var errorDescription: String? { "The computer is offline." }
}

/// Dictation with OpenAI picked, the computer's answers and the microphone in the test's hands, and a store to dictate through.
@MainActor private func dictating(hasKey: @escaping @MainActor () async throws -> Bool = { true },
                                  transcript: Pending<String> = Pending(), mic: Mic = Mic(), late: Late = Late(),
                                  _ body: (Dictation, BotStore) async -> Void) async {
    let suite = "DictationTests.\(UUID().uuidString)"
    let storage = SharedStore.Context(accountID: UUID().uuidString, suite: suite)
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let store = BotStore(computer: Computer(id: "dictation", name: "Mac", signKey: ""), storage: storage) { _ in
        throw HostError.unreachable
    }
    defer { store.retire() }
    let service = DictationService(picked: { .openAI },
                                   hasKey: { _, _ in try await hasKey() },
                                   allowMic: { true },
                                   openMic: { _, heard in
                                       mic.heard = heard
                                       return true
                                   },
                                   transcribe: { _, _, _ in try await transcript.call() },
                                   soundLate: { late.reported.append($0) },
                                   ended: { late.ended.append($0) },
                                   now: { MainActor.assumeIsolated { late.now } })
    await body(Dictation(service: service), store)
}

private extension Dictation {
    /// Records `bytes` of what `mic` hears and taps the bar's stop; the transcript changes the box through `edit`.
    func dictate(_ bytes: Int, from mic: Mic, on store: BotStore, edit: @escaping ((String) -> String) -> Void) async {
        await start(after: "", model: store, edit: edit)
        mic.heard?(Data(count: bytes), 0.5)
        #expect(await until { self.level > 0 })
        finish()
    }
}

/// The bar runs from the moment the microphone opens, so a first sound that comes late means lost words: reported once.
@MainActor @Test(arguments: [(Dictation.soundLateMs, [Dictation.soundLateMs]), (Dictation.soundLateMs - 1, [])])
func aLateFirstSoundIsReportedOnce(wait: Int, reported: [Int]) async {
    let mic = Mic(), late = Late()
    await dictating(mic: mic, late: late) { dictation, store in
        await dictation.start(after: "", model: store) { _ in }
        for level: Float in [0.5, 0.7] {
            late.now += TimeInterval(wait) / 1000
            mic.heard?(Data(count: 2), level)
            // The main thread gets to the sound only later: that isn't the microphone being late.
            late.now += 10
            #expect(await until { dictation.level == level })
        }
        dictation.stop()
        #expect(late.reported == reported)
    }
}

/// The bar's stop has the recording transcribed, and the words go after what's in the box when
/// they arrive, words typed while waiting included.
@MainActor @Test func aRecordingIsTranscribedAfterWhatTheBoxHoldsThen() async {
    let transcript = Pending<String>(), mic = Mic()
    await dictating(transcript: transcript, mic: mic) { dictation, store in
        var box = "Fix the bug"
        await dictation.dictate(Dictation.minBytes, from: mic, on: store) { box = $0(box) }
        #expect(dictation.phase == .transcribing)
        #expect(await transcript.asked())
        box += " now"
        transcript.answer("in the parser")
        #expect(await until { dictation.phase != .transcribing })
        #expect(box == "Fix the bug now in the parser")
        #expect(dictation.failure == nil)
    }
}

/// Send while recording: it runs once the transcript is in the box, and a second Send waits for it too.
@MainActor @Test func aSendWhileDictatingWaitsForTheTranscript() async {
    let transcript = Pending<String>(), mic = Mic()
    await dictating(transcript: transcript, mic: mic) { dictation, store in
        var box = "A", sent: [String] = []
        await dictation.start(after: box, model: store) { box = $0(box) }
        mic.heard?(Data(count: Dictation.minBytes), 0.5)
        #expect(await until { dictation.level > 0 })
        dictation.finish(thenSend: { sent.append(box) })
        dictation.finish(thenSend: { sent.append(box) })
        #expect(await transcript.asked())
        #expect(sent.isEmpty)
        transcript.answer("and the follow-up")
        #expect(await until { !sent.isEmpty })
        #expect(sent == ["A and the follow-up"])
    }
}

/// Folding the box while a send waits for the last words, or a send while the box waits to fold: the message goes, once.
@MainActor @Test(arguments: [true, false]) func aSendGoesWhenTheBoxIsFoldedWhileItWaits(sendFirst: Bool) async {
    let transcript = Pending<String>(), mic = Mic()
    await dictating(transcript: transcript, mic: mic) { dictation, store in
        var box = "A", done: [String] = []
        await dictation.start(after: box, model: store) { box = $0(box) }
        mic.heard?(Data(count: Dictation.minBytes), 0.5)
        #expect(await until { dictation.level > 0 })
        let send = { dictation.finish(thenSend: { done.append("sent: \(box)") }) }
        let fold = { dictation.finishToFold { done.append("folded") } }
        for press in sendFirst ? [send, fold] : [fold, send] { press() }
        #expect(await transcript.asked())
        transcript.answer("and the follow-up")
        #expect(await until { !done.isEmpty })
        #expect(done == ["sent: A and the follow-up"])
    }
}

/// Folding the box while dictating waits for the last words, which stay in it.
@MainActor @Test func foldingTheBoxWaitsForTheTranscript() async {
    let transcript = Pending<String>(), mic = Mic()
    await dictating(transcript: transcript, mic: mic) { dictation, store in
        var box = "A", folded: [String] = []
        await dictation.start(after: box, model: store) { box = $0(box) }
        mic.heard?(Data(count: Dictation.minBytes), 0.5)
        #expect(await until { dictation.level > 0 })
        dictation.finishToFold { folded.append(box) }
        #expect(await transcript.asked())
        #expect(folded.isEmpty)
        transcript.answer("and the follow-up")
        #expect(await until { !folded.isEmpty })
        #expect(folded == ["A and the follow-up"])
    }
}

/// A failed transcription sends nothing: what was typed stays in the box.
@MainActor @Test func aSendWhileDictatingSendsNothingWhenTranscriptionFails() async {
    let transcript = Pending<String>(), mic = Mic()
    await dictating(transcript: transcript, mic: mic) { dictation, store in
        var sent = false
        await dictation.start(after: "A", model: store) { _ in }
        mic.heard?(Data(count: Dictation.minBytes), 0.5)
        #expect(await until { dictation.level > 0 })
        dictation.finish(thenSend: { sent = true })
        #expect(await transcript.asked())
        transcript.fail(Offline())
        #expect(await until { dictation.phase != .transcribing })
        #expect(!sent && dictation.failure == "The computer is offline.")
    }
}

/// A stop (another chat, a call) while the transcript is on its way drops it when it comes, with the send waiting for it.
@MainActor @Test func aTranscriptArrivingAfterAStopIsDropped() async {
    let transcript = Pending<String>(), mic = Mic()
    await dictating(transcript: transcript, mic: mic) { dictation, store in
        var box = "Fix the bug", sent = false
        await dictation.start(after: box, model: store) { box = $0(box) }
        mic.heard?(Data(count: Dictation.minBytes), 0.5)
        #expect(await until { dictation.level > 0 })
        dictation.finish(thenSend: { sent = true })
        #expect(await transcript.asked())
        dictation.stop()
        #expect(dictation.phase != .transcribing)
        transcript.answer("too late")
        #expect(await until { transcript.returned == 1 })
        #expect(box == "Fix the bug" && !sent)
        #expect(dictation.failure == nil && dictation.phase != .transcribing)
    }
}

/// The bar's X drops the recording: a transcript already asked for never reaches the box, nor does the send waiting for it,
/// and what was typed stays, before the recording and since.
@MainActor @Test(arguments: [true, false]) func aDiscardedRecordingLeavesTheBoxToTheUser(whileTranscribing: Bool) async {
    let transcript = Pending<String>(), mic = Mic(), late = Late()
    await dictating(transcript: transcript, mic: mic, late: late) { dictation, store in
        var box = "Fix the bug", sent = false
        await dictation.start(after: box, model: store) { box = $0(box) }
        mic.heard?(Data(count: Dictation.minBytes), 0.5)
        #expect(await until { dictation.level > 0 })
        box += " today"
        if whileTranscribing {
            dictation.finish(thenSend: { sent = true })
            #expect(await transcript.asked())
        }
        dictation.discard()
        #expect(!dictation.busy)
        if whileTranscribing {
            transcript.answer("too late")
            #expect(await until { transcript.returned == 1 })
        }
        #expect(transcript.calls == (whileTranscribing ? 1 : 0))
        #expect(box == "Fix the bug today" && !sent && dictation.failure == nil)
        #expect(late.ended == [.init(outcome: .discarded, during: whileTranscribing ? .transcribing : .listening, provider: .openAI)])
    }
}

/// Each dictation reports once how it ended, a send asked for while a stop waits included.
@MainActor @Test func aDictationReportsOnceHowItEnded() async {
    let transcript = Pending<String>(), mic = Mic(), late = Late()
    await dictating(transcript: transcript, mic: mic, late: late) { dictation, store in
        await dictation.dictate(Dictation.minBytes, from: mic, on: store) { _ in }
        #expect(await transcript.asked())
        dictation.finish(thenSend: {})
        #expect(late.ended.isEmpty)
        transcript.answer("words")
        #expect(await until { !dictation.busy })
        await dictation.dictate(Dictation.minBytes, from: mic, on: store) { _ in }
        #expect(await transcript.asked())
        transcript.fail(Offline())
        #expect(await until { !dictation.busy })
        await dictation.dictate(2, from: mic, on: store) { _ in }
        await dictation.start(after: "", model: store) { _ in }
        dictation.stop()
        dictation.stop()
        #expect(late.ended.map(\.outcome) == [.sent, .failed, .stopped, .interrupted])
        #expect(late.ended.map(\.during) == [.transcribing, .transcribing, .listening, .listening])
    }
}

/// A failed transcription says why and leaves the box as it was.
@MainActor @Test func aFailedTranscriptionSaysWhy() async {
    let transcript = Pending<String>(), mic = Mic()
    await dictating(transcript: transcript, mic: mic) { dictation, store in
        var box = "Fix the bug"
        await dictation.dictate(Dictation.minBytes, from: mic, on: store) { box = $0(box) }
        #expect(await transcript.asked())
        transcript.fail(Offline())
        #expect(await until { dictation.phase != .transcribing })
        #expect(dictation.failure == "The computer is offline.")
        #expect(box == "Fix the bug")
    }
}

/// Under half a second is a tap of the mic: nothing goes out on the user's key, and a send goes right away.
@MainActor @Test func aTapOfTheMicSendsNothing() async {
    let transcript = Pending<String>(), mic = Mic()
    await dictating(transcript: transcript, mic: mic) { dictation, store in
        var sent = false
        await dictation.start(after: "", model: store) { _ in }
        mic.heard?(Data(count: Dictation.minBytes - 1), 0.5)
        #expect(await until { dictation.level > 0 })
        dictation.finish(thenSend: { sent = true })
        #expect(sent && dictation.phase != .transcribing)
        #expect(transcript.calls == 0)
    }
}

/// What the microphone heard before a stop never joins the next recording.
@MainActor @Test func audioHeardBeforeAStopIsDropped() async {
    let mic = Mic()
    await dictating(mic: mic) { dictation, store in
        await dictation.start(after: "", model: store) { _ in }
        let earlier = mic.heard
        dictation.stop()
        await dictation.start(after: "", model: store) { _ in }
        earlier?(Data(count: Dictation.minBytes), 0.9)
        mic.heard?(Data(), 0.5)
        #expect(await until { dictation.level == 0.5 })
        dictation.finish()
        #expect(dictation.phase != .transcribing)
    }
}

/// Without the provider's key on the computer it opens settings, and never opens the microphone.
@MainActor @Test func dictatingWithoutAKeyRequestsSettings() async {
    let key = Pending<Bool>(), mic = Mic()
    await dictating(hasKey: { try await key.call() }, mic: mic) { dictation, store in
        let starting = Task { await dictation.start(after: "", model: store) { _ in } }
        #expect(await key.asked())
        key.answer(false)
        await starting.value
        #expect(dictation.failure == nil && dictation.needsKey)
        #expect(dictation.phase != .listening && mic.heard == nil)
    }
}

/// With the computer out of reach the key check says why, and no recording starts.
@MainActor @Test func anUnreachableComputerSaysWhy() async {
    let key = Pending<Bool>(), mic = Mic()
    await dictating(hasKey: { try await key.call() }, mic: mic) { dictation, store in
        let starting = Task { await dictation.start(after: "", model: store) { _ in } }
        #expect(await key.asked())
        key.fail(Offline())
        await starting.value
        #expect(dictation.failure == "The computer is offline.")
        #expect(dictation.phase != .listening && mic.heard == nil)
    }
}

/// A stop while the key check is on its way wins, whatever the check says: no recording starts and nothing is reported.
@MainActor @Test(arguments: [true, false]) func aStopWhileTheKeyIsCheckedWins(checkAnswers: Bool) async {
    let key = Pending<Bool>(), mic = Mic()
    await dictating(hasKey: { try await key.call() }, mic: mic) { dictation, store in
        let starting = Task { await dictation.start(after: "", model: store) { _ in } }
        #expect(await key.asked())
        dictation.stop()
        if checkAnswers { key.answer(true) } else { key.fail(Offline()) }
        await starting.value
        #expect(dictation.phase != .listening && mic.heard == nil && dictation.failure == nil)
    }
}
