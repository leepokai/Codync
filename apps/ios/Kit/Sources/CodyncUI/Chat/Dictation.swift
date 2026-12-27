import AVFoundation
import CodyncKit
import CodyncSpeech
import SwiftUI

/// What dictating needs from outside `Dictation`: the provider picked beside the mic, whether the computer has the
/// user's key for it, the microphone, a recording's transcript, and on-device speech.
struct DictationService {
    var picked: @MainActor () -> VoiceProvider?
    var hasKey: @MainActor (VoiceProvider, BotStore) async throws -> Bool
    /// Whether the user lets the app record.
    var allowMic: @MainActor () async -> Bool
    /// Starts `engine`'s microphone, handing `heard` 16 kHz mono PCM16 and its level, 0…1; false when it can't be used.
    var openMic: @MainActor (_ engine: AVAudioEngine, _ heard: @escaping @Sendable (Data, Float) -> Void) -> Bool
    var transcribe: @MainActor (Data, VoiceProvider, BotStore) async throws -> String
    var speech = OnDeviceSpeech.live
    /// The open microphone's first sound took this many ms, `Dictation.soundLateMs` or more.
    var soundLate: @MainActor (Int) -> Void = { Analytics.shared.capture(.dictationSoundLate($0)) }
    /// A dictation the bar showed is over.
    var ended: @MainActor (AnalyticsEvent.DictationEnd) -> Void = { Analytics.shared.capture(.dictationEnded($0)) }
    var now: @Sendable () -> Date = { .now }

    /// The user's setting, this phone's microphone, and their computer on their own key.
    static var live: DictationService {
        DictationService(
            picked: { VoiceSettings.dictationProvider },
            hasKey: { provider, model in
                let status = try await model.ready().voiceStatus()
                VoiceSettings.remember(status)
                return status.configured(provider)
            },
            allowMic: { await AVAudioApplication.requestRecordPermission() },
            openMic: { Dictation.openMic($0, heard: $1) },
            transcribe: { pcm, provider, model in
                let said = try await Dictation.transcribe(pcm, provider: provider, on: model)
                VoiceUsage.add(seconds: pcm.count / MicTap.bytesPerSecond, for: provider)
                return said
            })
    }
}

/// Dictation into the message box. With on-device speech the words appear as they're recognized, after what was already
/// typed, until the bar's stop; it uses the call's language setting, whose speech model is downloaded the
/// first time. With a provider picked beside the mic, it records, and the bar's stop has the computer transcribe all
/// of it with the user's key; the transcript goes after what's in the box by then. The bar's X drops the recording and
/// what it wrote.
@MainActor @Observable
final class Dictation {
    /// What the dictation bar shows.
    enum Phase: Equatable {
        case idle
        /// The language's speech model is on its way; nothing is heard yet.
        case downloading(SpeechDownload)
        case listening
        /// Recorded for a provider, waiting for its transcript.
        case transcribing
    }

    private(set) var phase = Phase.idle {
        didSet { if (phase == .listening) != (oldValue == .listening) { CallAudioSession.dictating = phase == .listening } }
    }
    /// When it started listening, for the time the bar reads out.
    private(set) var startedAt = Date.now
    /// The microphone's level while listening, 0…1.
    private(set) var level: Float = 0
    /// Why the last dictation didn't start or ended early (a permission, the microphone, the network, the recognizer),
    /// until the next.
    var failure: String?
    var needsKey = false
    @ObservationIgnored private lazy var engine = AVAudioEngine()
    @ObservationIgnored private var events: AudioSessionEvents?
    /// Where the open microphone's sound goes.
    @ObservationIgnored private var heard: (@Sendable (Data, Float) -> Void)?
    /// Gets on-device speech ready. `stop()` leaves it to finish: the next dictation needs the same model.
    @ObservationIgnored private var preparing: Task<SpeechLanguage, any Error>?
    /// On-device speech, which recognizer it is, and whether that never gave the last words.
    @ObservationIgnored private var speech: (listener: SpeechListener, engine: SpeechEngine, lastWordsMissing: Bool)?
    /// Recording for a provider: what the microphone heard (16 kHz mono PCM16), and whose computer transcribes it.
    @ObservationIgnored private var recording: (provider: VoiceProvider, model: BotStore, pcm: Data)?
    /// Changes the box's text: on-device words take the place of the earlier ones; a transcript goes after the box as it is then.
    @ObservationIgnored private var edit: (((String) -> String) -> Void)?
    /// The box's text as on-device words leave it, and what of it is the user's own.
    @ObservationIgnored private var text = DictatedText(after: "")
    /// Which engine hears it, a provider or nil for on-device speech, and what ends it: the bar's stop or a send, once asked.
    @ObservationIgnored private var provider: VoiceProvider?
    @ObservationIgnored private var asked = AnalyticsEvent.DictationEnd.Outcome.stopped
    /// After the bar's stop, brings the words still on their way: a recording's transcript, or on-device speech's last
    /// ones. `stop()` cancels it, so no more pieces go out on the user's key.
    @ObservationIgnored private var lastWords: Task<Void, Never>?
    /// Runs once those are in the box (a send while dictating); dropped on a failure or a stop.
    @ObservationIgnored private var done: (() -> Void)?
    /// Bumped per start and stop, so a start still waiting (key check, permission, download) or a late
    /// result from an earlier recognition is dropped.
    @ObservationIgnored private var generation = 0
    @ObservationIgnored private let service: DictationService

    init(service: DictationService = .live) {
        self.service = service
    }

    /// A transcription request has to fit one channel message once base64-encoded: 20 s of audio
    /// (20.5 s with a short tail still fits).
    static let pieceBytes = MicTap.bytesPerSecond * 20
    /// Under half a second is a tap of the mic, not speech (and speech-to-text models invent words for silence).
    static let minBytes = MicTap.bytesPerSecond / 2
    /// An open microphone usually delivers its first sound well within this.
    nonisolated static let soundLateMs = 500
    /// Transcription requests in flight at once, under the channel's and the providers' limits.
    private static let inFlight = 3

    /// Starts with the engine picked beside the mic, after `draft`; a provider goes through `model`'s
    /// computer. A `stop()` (another chat, a call, a send) or another tap while it waits wins.
    func start(after draft: String, model: BotStore, edit: @escaping ((String) -> String) -> Void) async {
        guard !busy else { return }
        failure = nil
        needsKey = false
        generation += 1
        text = DictatedText(after: draft)
        provider = service.picked()
        if let provider {
            await record(provider, model: model, generation: generation, edit: edit)
        } else {
            await recognize(generation: generation, edit: edit)
        }
    }

    /// The bar shows: it's getting ready, listening, or waiting for a recording's transcript.
    var busy: Bool { phase != .idle }

    /// The bar's stop.
    func finish() { finish(.stopped) }

    /// A send while dictating: `send` runs once the last words are in the box, not after a failure.
    func finish(thenSend send: @escaping () -> Void) { finish(.sent, then: send) }

    /// On-device speech gives its last words; a recording gets transcribed. `done` runs once they are in the box.
    private func finish(_ outcome: AnalyticsEvent.DictationEnd.Outcome, then done: (() -> Void)? = nil) {
        // Already waiting for them: `done` waits too, so a second send doesn't go before the words.
        if lastWords != nil {
            guard let done else { return }
            self.done = done
            asked = outcome
            return
        }
        asked = outcome
        if let speech {
            engine.stopMicrophone()
            let generation = generation
            self.done = done
            lastWords = Task {
                await speech.listener.finish()
                guard generation == self.generation else { return }
                let done = self.done
                end(asked)
                done?()
            }
        } else if let recording, recording.pcm.count >= Self.minBytes {
            transcribe(recording, then: done)
        } else {
            end(outcome)
            done?()
        }
    }

    /// `finish()` for folding the box away. A send already waiting for the last words keeps its place: it would be
    /// lost with the box, and folds it itself.
    func finishToFold(_ fold: @escaping () -> Void) {
        if done == nil { finish(.stopped, then: fold) }
    }

    private func transcribe(_ recording: (provider: VoiceProvider, model: BotStore, pcm: Data), then done: (() -> Void)?) {
        let edit = edit
        close()
        let generation = generation
        phase = .transcribing
        self.done = done
        lastWords = Task {
            do {
                let said = try await service.transcribe(recording.pcm, recording.provider, recording.model)
                guard generation == self.generation else { return }
                edit? { $0.joined(with: said) }
                let done = self.done
                end(asked)
                done?()
            } catch {
                guard generation == self.generation else { return }
                failure = error.localizedDescription
                end(.failed)
            }
        }
    }

    /// The bar's X: nothing dictated stays. The words already in the box leave it, those still on their way never come, a
    /// send waiting for them is off, and a speech model still downloading stops too; what the user wrote stays.
    func discard() {
        if case .downloading = phase { preparing?.cancel() }
        let edit = edit, text = text
        end(.discarded)
        edit? { text.discarded(from: $0) }
    }

    /// Something else ends it (another chat, a call, the camera): drops anything still on its way.
    func stop() { end(.interrupted) }

    private func end(_ outcome: AnalyticsEvent.DictationEnd.Outcome, failure: SpeechFailure? = nil) {
        let during: AnalyticsEvent.DictationEnd.Phase? = switch phase {
        case .idle: nil
        case .downloading: .downloading
        case .listening: .listening
        case .transcribing: .transcribing
        }
        if let during { service.ended(AnalyticsEvent.DictationEnd(outcome: outcome, during: during, provider: provider)) }
        close(failure)
    }

    /// Lets go of the microphone, the recognizer and everything still on its way.
    private func close(_ failure: SpeechFailure? = nil) {
        generation += 1
        lastWords?.cancel()
        lastWords = nil
        done = nil
        if let speech {
            speech.listener.cancel()
            service.speech.ended(.dictation, by: speech.engine, failure, lastWordsMissing: speech.lastWordsMissing)
        }
        speech = nil
        recording = nil
        edit = nil
        heard = nil
        events?.stop()
        events = nil
        if phase == .listening {
            engine.stopMicrophone()
            try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        }
        phase = .idle
        level = 0
    }

    /// On-device speech couldn't start, or gave up: the words so far stay in the box.
    private func fail(_ failure: SpeechFailure) {
        if speech == nil { service.speech.ended(.dictation, by: nil, failure, lastWordsMissing: false) }
        end(.failed, failure: failure)
        self.failure = failure.message(in: .dictation)
    }

    private func recognize(generation: Int, edit: @escaping ((String) -> String) -> Void) async {
        let allowed = await service.allowMic()
        guard generation == self.generation else { return }
        guard allowed else { return fail(.microphoneAccess) }
        let preparing = Task { [speech = service.speech] in
            try await speech.ready { [weak self] in if generation == self?.generation { self?.phase = .downloading($0) } }
        }
        self.preparing = preparing
        let ready = await preparing.result
        guard generation == self.generation else { return }
        do {
            let language = try ready.get()
            let listener = SpeechListener(language, recognize: service.speech.recognize(language)) { [weak self] in
                if generation == self?.generation { self?.recognized($0) }
            }
            speech = (listener, language.engine, lastWordsMissing: false)
            guard openMic({ listener.hear($0, level: $1) }) else { return fail(.microphone) }
            self.edit = edit
        } catch {
            fail(error as? SpeechFailure ?? .download)
        }
    }

    private func recognized(_ event: SpeechListener.Event) {
        switch event {
        case .started: break
        case .level(let level): self.level = level
        case .heard(let words), .said(let words): edit? { self.text.heard(words, in: $0) }
        case .lastWordsMissing: speech?.lastWordsMissing = true
        case .failed(let failure): fail(failure)
        }
    }

    /// Records for `provider` once the computer has its key, so nothing said is lost to a missing one.
    private func record(_ provider: VoiceProvider, model: BotStore, generation: Int, edit: @escaping ((String) -> String) -> Void) async {
        do {
            let hasKey = try await service.hasKey(provider, model)
            guard generation == self.generation else { return }
            guard hasKey else {
                needsKey = true
                return
            }
        } catch {
            if generation == self.generation { failure = error.localizedDescription }
            return
        }
        let allowed = await service.allowMic()
        guard generation == self.generation else { return }
        guard allowed else {
            failure = SpeechFailure.microphoneAccess.message(in: .dictation)
            return
        }
        guard openMic({ [weak self, now = service.now] pcm, level in
            // Taken here, on the audio thread: a busy main thread isn't a late microphone.
            let heardAt = now()
            Task { @MainActor in self?.recorded(pcm, level: level, at: heardAt, generation: generation) }
        }) else {
            failure = SpeechFailure.microphone.message(in: .dictation)
            return
        }
        self.edit = edit
        recording = (provider, model, Data())
    }

    private func recorded(_ pcm: Data, level: Float, at heardAt: Date, generation: Int) {
        guard generation == self.generation, let isFirst = recording?.pcm.isEmpty else { return }
        if isFirst {
            let delay = Int(heardAt.timeIntervalSince(startedAt) * 1000)
            if delay >= Self.soundLateMs { service.soundLate(delay) }
        }
        recording?.pcm.append(pcm)
        self.level = level
    }

    /// Listens to the microphone from here on, `heard` taking its sound; false when it can't be used.
    private func openMic(_ heard: @escaping @Sendable (Data, Float) -> Void) -> Bool {
        guard service.openMic(engine, heard) else { return false }
        self.heard = heard
        startedAt = service.now()
        phase = .listening
        events = AudioSessionEvents(engine: engine, interrupted: { [weak self] in self?.interrupted($0) },
                                    reconfigured: { [weak self] in self?.reopenMic() })
        return true
    }

    /// Another app that takes the audio (a phone call, Siri) ends it as the bar's stop does.
    func interrupted(_ change: AudioInterruption) {
        if case .began = change { finish(.interrupted) }
    }

    /// A route change (AirPods) stopped the microphone: it goes on with the new one, or ends with what was said so far.
    private func reopenMic() {
        guard let heard, lastWords == nil, !engine.isRunning, !service.openMic(engine, heard) else { return }
        failure = SpeechFailure.microphone.message(in: .dictation)
        finish(.failed)
    }

    /// The call's audio session (a recording tap on a `.record` session fails on some routes) and `engine`'s microphone.
    /// False, with everything let go, when the microphone can't be used.
    fileprivate static func openMic(_ engine: AVAudioEngine, heard: @escaping @Sendable (Data, Float) -> Void) -> Bool {
        let audio = AVAudioSession.sharedInstance()
        do {
            try audio.setCategory(.playAndRecord, mode: .default, options: [.defaultToSpeaker, .allowBluetoothHFP, .duckOthers])
            try audio.setActive(true)
            try PhoneMicrophone.start(on: engine, heard)
            return true
        } catch {
            engine.stopMicrophone()
            try? audio.setActive(false, options: .notifyOthersOnDeactivation)
            return false
        }
    }

    /// Byte ranges of a recording's 20 s pieces; a tail under half a second stays with the piece before.
    static func pieces(of count: Int) -> [Range<Int>] {
        var starts = Array(stride(from: 0, to: count, by: pieceBytes))
        if starts.count > 1, let last = starts.last, count - last < minBytes { starts.removeLast() }
        return zip(starts, starts.dropFirst() + [count]).map { $0..<$1 }
    }

    /// The recording in pieces, a few transcribed at a time and joined in order.
    fileprivate static func transcribe(_ pcm: Data, provider: VoiceProvider, on store: BotStore) async throws -> String {
        // Asked for now, not at the start: a reconnect while recording replaces the client.
        let client = try await store.ready()
        let model = VoiceSettings.transcribeModel(provider)
        let wavs = pieces(of: pcm.count).map { MicTap.wav(pcm.subdata(in: $0)) }
        let texts = try await withThrowingTaskGroup(of: (Int, String).self) { group in
            var texts = [String](repeating: "", count: wavs.count)
            func keep(_ result: (Int, String)) { texts[result.0] = result.1.trimmingCharacters(in: .whitespacesAndNewlines) }
            for (i, wav) in wavs.enumerated() {
                if i >= inFlight, let done = try await group.next() { keep(done) }
                try Task.checkCancellation()
                group.addTask { (i, try await client.voiceTranscribe(provider, model: model, wav: wav)) }
            }
            for try await done in group { keep(done) }
            return texts
        }
        return VoiceSettings.inReadersScript(texts.filter { !$0.isEmpty }.reduce("") { $0.joined(with: $1) })
    }
}
