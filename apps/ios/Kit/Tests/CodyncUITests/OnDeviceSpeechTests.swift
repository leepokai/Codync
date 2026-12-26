import AVFoundation
import CodyncSpeech
import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// On-device speech in the test's hands: a language whose model has to be downloaded or not, a microphone, and a
/// recognizer that writes down the sound the test plays (`say`).
@MainActor private final class FakePhone {
    var language: SpeechLanguage? = SpeechLanguage(id: "en-US", engine: .speechTranscriber)
    var allowsMic = true
    var hasMic = true
    /// The model isn't on the phone yet: the test downloads it (`arrive`) or has that fail (`miss`).
    var needsModel = false
    /// Its recognizer never gives the last words.
    var losesLastWords = false
    private(set) var isCancelled = false
    private var downloading: (@MainActor (Double?) -> Void)?
    private var download: CheckedContinuation<Void, any Error>?
    private(set) var events: [AnalyticsEvent] = []
    /// The engine the microphone was opened on, and how often it was.
    private(set) var engine: AVAudioEngine?
    private(set) var opened = 0
    /// What the message box holds, and what a call sent.
    var box = ""
    var sent: [String] = []
    private var heard: (@Sendable (Data, Float) -> Void)?

    var speech: OnDeviceSpeech {
        OnDeviceSpeech(language: { self.language }, prepare: { _, downloading in try await self.prepare(downloading) },
                       recognize: { [losesLastWords] _ in { Self.recognize($0, losingLast: losesLastWords) } },
                       capture: { self.events.append($0) })
    }

    private func prepare(_ downloading: @escaping @MainActor (Double?) -> Void) async throws {
        guard needsModel else { return }
        self.downloading = downloading
        downloading(nil)
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { download = $0 }
        } onCancel: {
            Task { @MainActor in
                self.isCancelled = true
                self.miss(CancellationError())
            }
        }
    }

    func progress(_ share: Double) { downloading?(share) }

    func arrive() {
        needsModel = false
        download?.resume()
        download = nil
    }

    func miss(_ error: any Error) {
        download?.resume(throwing: error)
        download = nil
    }

    func open(_ engine: AVAudioEngine, _ heard: @escaping @Sendable (Data, Float) -> Void) throws {
        guard hasMic else { throw SpeechFailure.microphone }
        (self.engine, self.heard) = (engine, heard)
        opened += 1
    }

    /// The microphone hears `words`, a quarter of a second of them; none is quiet.
    func say(_ words: String = "") {
        heard?(Data(words.utf8) + Data(count: MicTap.bytesPerSecond / 4 - words.utf8.count), words.isEmpty ? 0 : 0.6)
    }

    /// The route changed (AirPods): the engine stopped, and says so.
    func changeRoute() { NotificationCenter.default.post(name: .AVAudioEngineConfigurationChange, object: engine) }

    /// Writes the words down as they come; all of them are final, with a mark, once the sound ends.
    private nonisolated static func recognize(_ sound: AsyncStream<Data>, losingLast: Bool) -> AsyncThrowingStream<SpeechResult, any Error> {
        AsyncThrowingStream { results in
            let hearing = Task {
                var words: [String] = []
                for await pcm in sound where pcm.first != 0 {
                    words.append(String(decoding: pcm.prefix { $0 != 0 }, as: UTF8.self))
                    results.yield(SpeechResult(text: words.joined(separator: " "), isFinal: false))
                }
                if losingLast { return }
                if !words.isEmpty { results.yield(SpeechResult(text: words.joined(separator: " ") + ".", isFinal: true)) }
                results.finish()
            }
            results.onTermination = { _ in hearing.cancel() }
        }
    }
}

private let failures: [SpeechFailure] = [.language, .offline, .download]

// MARK: dictation

@MainActor @Suite struct OnDeviceDictationTests {
    private let phone = FakePhone()

    /// Dictates on `phone` after `draft`.
    private func dictating(after draft: String = "", _ body: @MainActor (Dictation) async -> Void) async {
        let suite = "OnDeviceDictationTests.\(UUID().uuidString)"
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        let store = BotStore(computer: Computer(id: "dictation", name: "Mac", signKey: ""),
                             storage: SharedStore.Context(accountID: UUID().uuidString, suite: suite)) { _ in throw HostError.unreachable }
        defer { store.retire() }
        let dictation = Dictation(service: DictationService(
            picked: { nil }, hasKey: { _, _ in false }, allowMic: { phone.allowsMic },
            openMic: { engine, heard in (try? phone.open(engine, heard)) != nil },
            transcribe: { _, _, _ in "" }, speech: phone.speech, ended: { _ in }))
        defer { dictation.stop() }
        phone.box = draft
        Task { await dictation.start(after: draft, model: store) { phone.box = $0(phone.box) } }
        await body(dictation)
    }

    /// The words appear after what was typed as they're recognized, and a send while dictating waits for the last ones.
    @Test func theLastWordsAreInTheBoxBeforeASend() async {
        await dictating(after: "Fix the bug") { dictation in
            #expect(await until { dictation.phase == .listening })
            phone.say("in the")
            #expect(await until { phone.box == "Fix the bug in the" })
            phone.say("parser")
            var sent: [String] = []
            dictation.finish(thenSend: { sent.append("dropped") })
            dictation.finish(thenSend: { sent.append(phone.box) })
            #expect(sent.isEmpty)
            #expect(await until { !dictation.busy })
            #expect(sent == ["Fix the bug in the parser."])
            #expect(phone.events == [.onDeviceSpeech(.dictation, engine: "speech_transcriber", failure: nil)])
        }
    }

    /// Last words that never come don't hold a send back for good, and analytics hears of them.
    @Test func aSendNeverWaitsForeverForTheLastWords() async {
        phone.losesLastWords = true
        await dictating { dictation in
            #expect(await until { dictation.phase == .listening })
            phone.say("Run the")
            #expect(await until { phone.box == "Run the" })
            var sent = false
            dictation.finish(thenSend: { sent = true })
            #expect(await until(6) { sent })
            #expect(phone.box == "Run the" && !dictation.busy)
            #expect(phone.events == [.onDeviceSpeech(.dictation, engine: "speech_transcriber", failure: nil, lastWordsMissing: true)])
        }
    }

    /// The first time, the language's model is downloaded: the pill says so, and the microphone opens only once it's here.
    @Test func nothingIsHeardUntilTheSpeechModelIsHere() async {
        phone.needsModel = true
        await dictating { dictation in
            #expect(await until { dictation.busy })
            phone.progress(0.42)
            guard case .downloading(let download) = dictation.phase else { return #expect(Bool(false), "no download shows") }
            #expect(download.share == 0.42 && !download.language.isEmpty)
            #expect(phone.opened == 0)
            phone.arrive()
            #expect(await until { dictation.phase == .listening })
            #expect(phone.opened == 1)
            #expect(phone.events == [.speechModelDownload(engine: "speech_transcriber", .installed, seconds: 0)])
        }
    }

    /// The bar says what it waits for, a call the language too.
    @Test func aDownloadSaysHowFarItIs() {
        let words = [SpeechDownload(language: "French", share: nil), SpeechDownload(language: "French", share: 0.429)].map {
            [$0.label, $0.line]
        }
        #expect(words == [["Getting ready…", "Getting French speech ready…"],
                          ["Getting ready… 42%", "Getting French speech ready… 42%"]])
    }

    /// The bar's X takes the words back out and drops those still to come; what the user typed stays, before and since.
    @Test func discardingLeavesOnlyWhatTheUserWrote() async {
        await dictating(after: "Fix the bug") { dictation in
            #expect(await until { dictation.phase == .listening })
            phone.say("in the")
            #expect(await until { phone.box == "Fix the bug in the" })
            phone.box += " please"
            phone.say("parser")
            #expect(await until { phone.box == "Fix the bug in the parser please" })
            var sent = false
            dictation.finish(thenSend: { sent = true })
            dictation.discard()
            #expect(!dictation.busy && phone.box == "Fix the bug please")
            phone.say("too late")
            for _ in 0..<20 { await Task.yield() }
            #expect(phone.box == "Fix the bug please" && !sent && dictation.failure == nil)
        }
    }

    /// The bar's X stops the download, without a word about it.
    @Test func cancellingStopsTheDownload() async {
        phone.needsModel = true
        await dictating { dictation in
            #expect(await until { dictation.busy })
            dictation.discard()
            #expect(!dictation.busy)
            #expect(await until { phone.isCancelled })
            #expect(await until { phone.events == [.speechModelDownload(engine: "speech_transcriber", .cancelled, seconds: 0)] })
            #expect(dictation.failure == nil && phone.opened == 0)
        }
    }

    /// Another chat, or a send: the model still comes, for the next time, but the microphone stays closed.
    @Test func leavingLetsTheDownloadFinish() async {
        phone.needsModel = true
        await dictating { dictation in
            #expect(await until { dictation.busy })
            var sent = false
            dictation.finish(thenSend: { sent = true })
            #expect(sent && !dictation.busy)
            phone.progress(0.5)
            #expect(!dictation.busy)
            phone.arrive()
            #expect(await until { phone.events == [.speechModelDownload(engine: "speech_transcriber", .installed, seconds: 0)] })
            #expect(!phone.isCancelled && !dictation.busy && phone.opened == 0)
        }
    }

    @Test(arguments: failures) func aFailedStartSaysWhatHelps(failure: SpeechFailure) async {
        phone.needsModel = true
        if failure == .language { phone.language = nil }
        await dictating { dictation in
            if failure != .language {
                #expect(await until { dictation.busy })
                phone.miss(failure)
            }
            #expect(await until { dictation.failure == failure.message(in: .dictation) })
            #expect(!dictation.busy && phone.opened == 0)
            #expect(phone.events.last == .onDeviceSpeech(.dictation, engine: nil, failure: failure.rawValue))
        }
    }

    @Test func withoutAMicrophoneItSaysSo() async {
        phone.hasMic = false
        await dictating { dictation in
            #expect(await until { dictation.failure == "The microphone isn't available." })
            #expect(!dictation.busy)
            #expect(phone.events == [.onDeviceSpeech(.dictation, engine: "speech_transcriber", failure: "microphone")])
        }
    }

    /// AirPods come or go: the microphone opens on the new route, and the words before stay.
    @Test func aRouteChangeKeepsTheWords() async {
        await dictating { dictation in
            #expect(await until { dictation.phase == .listening })
            phone.say("Run the")
            #expect(await until { phone.box == "Run the" })
            phone.changeRoute()
            #expect(phone.opened == 2)
            phone.say("tests")
            #expect(await until { phone.box == "Run the tests" })
            phone.hasMic = false
            phone.changeRoute()
            #expect(await until { !dictation.busy })
            #expect(phone.box == "Run the tests." && dictation.failure == "The microphone isn't available.")
        }
    }

    /// A phone call or Siri takes the microphone: dictation ends with what was said.
    @Test func anotherAppTakingTheAudioEndsItWithTheWords() async {
        await dictating { dictation in
            #expect(await until { dictation.phase == .listening })
            phone.say("Run the tests")
            dictation.interrupted(.began)
            #expect(await until { !dictation.busy })
            #expect(phone.box == "Run the tests." && dictation.failure == nil)
        }
    }
}

// MARK: call

@MainActor @Suite struct OnDeviceCallTests {
    private let phone = FakePhone()

    /// A call on `phone`.
    private func calling(_ body: @MainActor (OnDeviceEngine) async -> Void) async {
        let call = OnDeviceEngine(speech: phone.speech, microphone: .init(
            allowed: { phone.allowsMic }, activate: {}, open: { try phone.open($0, $1) })) { phone.sent.append($0) }
        Task { await call.start() }
        await body(call)
        call.end()
    }

    /// Each sentence goes out after its pause, and the microphone stays open for the next.
    @Test func aPauseSendsWhatWasSaid() async {
        await calling { call in
            #expect(await until { call.phase == .listening })
            for sentence in ["Run the tests", "Then fix the parser"] {
                let before = phone.sent.count
                phone.say()
                phone.say(sentence)
                #expect(await until { phone.say(); return phone.sent.count > before })
            }
            #expect(phone.sent == ["Run the tests.", "Then fix the parser."])
            #expect(call.phase == .listening && phone.opened == 1)
        }
        #expect(phone.events == [.onDeviceSpeech(.call, engine: "speech_transcriber", failure: nil)])
    }

    /// A sentence whose last words never come is sent without them, and analytics hears of it once.
    @Test func aSentenceIsSentWithoutItsMissingLastWords() async {
        phone.losesLastWords = true
        await calling { call in
            #expect(await until { call.phase == .listening })
            phone.say()
            phone.say("Run the")
            #expect(await until(6) { phone.say(); return !phone.sent.isEmpty })
            #expect(phone.sent == ["Run the"] && call.phase == .listening)
        }
        #expect(phone.events == [.onDeviceSpeech(.call, engine: "speech_transcriber", failure: nil, lastWordsMissing: true)])
    }

    /// The call says which speech model it's getting, and listens once it's here.
    @Test func aCallWaitsForTheSpeechModel() async {
        phone.needsModel = true
        await calling { call in
            #expect(await until { call.download != nil })
            phone.progress(0.5)
            #expect(call.download?.share == 0.5 && call.phase == .starting)
            #expect(phone.opened == 0)
            phone.arrive()
            #expect(await until { call.phase == .listening })
            #expect(call.download == nil && phone.opened == 1)
        }
    }

    @Test func hangingUpStopsTheDownload() async {
        phone.needsModel = true
        await calling { call in
            #expect(await until { call.download != nil })
            call.end()
            #expect(await until { phone.isCancelled })
            #expect(await until { call.download == nil })
            #expect(call.phase == .starting && phone.opened == 0)
        }
        #expect(phone.events == [.speechModelDownload(engine: "speech_transcriber", .cancelled, seconds: 0)])
    }

    @Test(arguments: zip(failures, [.provider, .connection, .connection] as [VoiceFailureKind]))
    func aCallThatCantHearSaysWhy(failure: SpeechFailure, kind: VoiceFailureKind) async {
        phone.needsModel = true
        if failure == .language { phone.language = nil }
        await calling { call in
            if failure != .language {
                #expect(await until { call.download != nil })
                phone.miss(failure)
            }
            #expect(await until { call.phase == .failed(failure.message(in: .call), kind) })
        }
        #expect(phone.events.last == .onDeviceSpeech(.call, engine: nil, failure: failure.rawValue))
    }

    @Test func aCallWithoutTheMicrophoneSaysWhy() async {
        phone.allowsMic = false
        await calling { call in
            #expect(await until { call.phase == .failed(SpeechFailure.microphoneAccess.message(in: .call), .microphone) })
        }
        phone.allowsMic = true
        phone.hasMic = false
        await calling { call in
            #expect(await until { call.phase == .failed("The microphone isn't available.", .microphone) })
        }
    }

    /// Muted, and while another app has the audio, nothing is heard; what was being said then is dropped.
    @Test func mutingAndInterruptionsCloseTheMicrophone() async {
        await calling { call in
            #expect(await until { call.phase == .listening })
            phone.say("Never mind")
            call.muted = true
            #expect(await until { phone.say(); return call.level == 0 })
            call.muted = false
            #expect(phone.opened == 2)
            call.interrupted(.began)
            #expect(call.phase == .interrupted)
            call.interrupted(.ended(shouldResume: true))
            #expect(call.phase == .listening && phone.opened == 3)
            phone.say()
            phone.say("Run the tests")
            #expect(await until { phone.say(); return !phone.sent.isEmpty })
            #expect(phone.sent == ["Run the tests."])
        }
    }

    /// AirPods come or go in the middle of a sentence: it goes on with the new microphone.
    @Test func aRouteChangeKeepsTheSentence() async {
        await calling { call in
            #expect(await until { call.phase == .listening })
            phone.say()
            phone.say("Run the")
            #expect(await until { call.level > 0 })
            phone.changeRoute()
            #expect(phone.opened == 2)
            phone.say("tests")
            #expect(await until { phone.say(); return !phone.sent.isEmpty })
            #expect(phone.sent == ["Run the tests."])
        }
    }
}

// MARK: settings

/// The call settings list the system's language and every one the phone hears, and show the saved one however an earlier
/// version wrote it, also when it takes a newer iPhone (Dutch); one nothing hears anymore shows as the system's.
@Test(arguments: [("", ""), ("zh_TW", "zh-TW"), ("en-US", "en-US"), ("nl_NL", "nl-NL"), ("wuu-CN", "")])
func theSettingsShowTheLanguageHeard(saved: String, picked: String) async {
    let locales = ["en_US", "zh_TW"].map(Locale.init(identifier:))
    let catalog = SpeechCatalog([.init(.dictationTranscriber, locales: { locales }, match: { asked in
        locales.first { $0.language.languageCode == asked.language.languageCode }
    })])
    let languages = await OnDeviceSpeech.languages(saved: saved, in: catalog)
    #expect(Set(languages.options.map(\.id)) == ["", "en-US", "zh-TW", picked] && languages.options.first?.label == "System")
    #expect(languages.picked == picked)
}
