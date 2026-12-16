import AVFoundation
import CodyncKit
import Speech
import SwiftUI

/// What dictating with a provider needs from outside `Dictation`: the provider picked beside the
/// mic, whether the computer has the user's key for it, the microphone, and a recording's transcript.
struct DictationService {
    var picked: @MainActor () -> VoiceProvider?
    var hasKey: @MainActor (VoiceProvider, BotStore) async throws -> Bool
    /// Whether the user lets the app record.
    var allowMic: @MainActor () async -> Bool
    /// Starts `engine`'s microphone, handing `heard` 16 kHz mono PCM16 and its level, 0…1; false when it can't be used.
    var openMic: @MainActor (_ engine: AVAudioEngine, _ heard: @escaping @Sendable (Data, Float) -> Void) -> Bool
    var transcribe: @MainActor (Data, VoiceProvider, BotStore) async throws -> String
    /// The open microphone's first sound took this many ms, `Dictation.soundLateMs` or more.
    var soundLate: @MainActor (Int) -> Void = { Analytics.shared.capture(.dictationSoundLate($0)) }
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
            openMic: { engine, heard in Dictation.openMic(engine, bufferSize: 2048) { MicTap.pcm16k(from: $0, out: heard) } },
            transcribe: { pcm, provider, model in
                let said = try await Dictation.transcribe(pcm, provider: provider, on: model)
                VoiceUsage.add(seconds: pcm.count / MicTap.bytesPerSecond, for: provider)
                return said
            })
    }
}

/// Dictation into the message box. With on-device speech the words appear as they're recognized,
/// after what was already typed (words after a pause go after the ones before), and the recording
/// pill's stop, or the recognizer finishing, stops it; it uses the call's language setting. With a
/// provider picked beside the mic, it records, and the pill's stop has the computer transcribe all
/// of it with the user's key; the transcript goes after what's in the box by then.
@MainActor @Observable
final class Dictation {
    private(set) var listening = false {
        didSet { if listening != oldValue { CallAudioSession.dictating = listening } }
    }
    /// Recorded for a provider, waiting for its transcript.
    private(set) var transcribing = false
    /// When it started listening, for the recording pill's time.
    private(set) var startedAt = Date.now
    /// The microphone's level while listening, 0…1.
    private(set) var level: Float = 0
    /// Why the last dictation didn't start or ended early (a permission, the microphone, the network, the recognizer),
    /// until the next.
    var failure: String?
    var needsKey = false
    @ObservationIgnored private lazy var engine = AVAudioEngine()
    @ObservationIgnored private var request: SFSpeechAudioBufferRecognitionRequest?
    @ObservationIgnored private var task: SFSpeechRecognitionTask?
    /// Recording for a provider: what the microphone heard (16 kHz mono PCM16), and whose computer transcribes it.
    @ObservationIgnored private var recording: (provider: VoiceProvider, model: BotStore, pcm: Data)?
    /// Changes the box's text: on-device words replace what follows `before`; a transcript goes after the box as it is then.
    @ObservationIgnored private var edit: (((String) -> String) -> Void)?
    /// The box when dictation started.
    @ObservationIgnored private var before = ""
    /// What the on-device recognizer heard since then.
    @ObservationIgnored private var segments = SpeechSegments()
    /// A recording's transcription; `stop()` cancels it so no more pieces go out on the user's key.
    @ObservationIgnored private var transcription: Task<Void, Never>?
    /// Runs once the transcript is in the box (a send while dictating); dropped on a failure or a stop.
    @ObservationIgnored private var done: (() -> Void)?
    /// Bumped per start and stop, so a start still waiting (key check, permission) or a late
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
        before = draft
        segments = SpeechSegments()
        if let provider = service.picked() {
            await record(provider, model: model, generation: generation, edit: edit)
        } else {
            await recognize(generation: generation, edit: edit)
        }
    }

    /// Listening, or waiting for a recording's transcript.
    var busy: Bool { listening || transcribing }

    /// The pill's stop, or a send while dictating: on-device speech has already typed its words; a recording gets
    /// transcribed. `done` runs once the words are in the box, not after a failure.
    func finish(then done: (() -> Void)? = nil) {
        // Still transcribing: `done` waits for it too, so a second send doesn't go before the words.
        if transcribing {
            if let done { self.done = done }
            return
        }
        guard let recording else {
            stop()
            done?()
            return
        }
        let edit = edit
        stop()
        guard recording.pcm.count >= Self.minBytes else {
            done?()
            return
        }
        let generation = generation
        transcribing = true
        self.done = done
        transcription = Task {
            do {
                let said = try await service.transcribe(recording.pcm, recording.provider, recording.model)
                guard generation == self.generation else { return }
                edit? { SpeechSegments.join($0, said) }
            } catch {
                guard generation == self.generation else { return }
                failure = error.localizedDescription
                self.done = nil
            }
            transcribing = false
            let done = self.done
            self.done = nil
            done?()
        }
    }

    /// Stops now and drops anything still on its way.
    func stop() {
        generation += 1
        transcription?.cancel()
        transcription = nil
        done = nil
        task?.cancel()
        task = nil
        request?.endAudio()
        request = nil
        recording = nil
        transcribing = false
        edit = nil
        // Only a running engine: touching `inputNode` starts the audio system (on every send and chat change), and on
        // a busy simulator its start can time out and abort the process. A tap left on a stopped engine is replaced
        // when the microphone opens again.
        if listening {
            if engine.isRunning {
                engine.inputNode.removeTap(onBus: 0)
                engine.stop()
            }
            try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        }
        listening = false
        level = 0
    }

    private func recognize(generation: Int, edit: @escaping ((String) -> String) -> Void) async {
        let micAllowed = await AVAudioApplication.requestRecordPermission()
        guard generation == self.generation else { return }
        guard micAllowed else {
            failure = "Allow microphone access in Settings to dictate."
            return
        }
        let speechAllowed = await OnDeviceSpeech.authorized()
        guard generation == self.generation else { return }
        guard speechAllowed else {
            failure = "Allow Speech Recognition in Settings to dictate."
            return
        }
        guard let recognizer = OnDeviceSpeech.recognizer(), recognizer.isAvailable else {
            failure = OnDeviceSpeech.unavailable
            return
        }
        let request = OnDeviceSpeech.request(for: recognizer)
        guard Self.openMic(engine, bufferSize: 1024, tap: { _ in OnDeviceEngine.tap(request) { [weak self] level in
            Task { @MainActor in if self?.listening == true { self?.level = level } }
        } }) else {
            failure = "The microphone isn't available."
            return
        }
        self.edit = edit
        self.request = request
        startedAt = .now
        listening = true
        task = recognizer.recognitionTask(with: request, resultHandler: Self.results(self, generation: generation))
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
            failure = "Allow microphone access in Settings to dictate."
            return
        }
        guard service.openMic(engine, { [weak self, now = service.now] pcm, level in
            // Taken here, on the audio thread: a busy main thread isn't a late microphone.
            let heardAt = now()
            Task { @MainActor in self?.recorded(pcm, level: level, at: heardAt, generation: generation) }
        }) else {
            failure = "The microphone isn't available."
            return
        }
        self.edit = edit
        recording = (provider, model, Data())
        startedAt = service.now()
        listening = true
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

    /// The call's audio session (a recording tap on a `.record` session fails on some routes) and
    /// `tap` on `engine`'s microphone. False, with everything let go, when the microphone can't be used.
    fileprivate static func openMic(_ engine: AVAudioEngine, bufferSize: AVAudioFrameCount, tap: (AVAudioFormat) -> AVAudioNodeTapBlock) -> Bool {
        let audio = AVAudioSession.sharedInstance()
        do {
            try audio.setCategory(.playAndRecord, mode: .default, options: [.defaultToSpeaker, .allowBluetoothHFP, .duckOthers])
            try audio.setActive(true)
            let input = engine.inputNode
            let format = try MicTap.format(of: input)
            input.removeTap(onBus: 0)
            input.installTap(onBus: 0, bufferSize: bufferSize, format: format, block: tap(format))
            engine.prepare()
            try engine.start()
            return true
        } catch {
            engine.inputNode.removeTap(onBus: 0)
            if engine.isRunning { engine.stop() }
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
        return VoiceSettings.inReadersScript(texts.filter { !$0.isEmpty }.reduce("", SpeechSegments.join))
    }

    private func recognized(_ text: String, final: Bool, ends: Bool, generation: Int) {
        guard generation == self.generation else { return }
        let said = SpeechSegments.join(before, segments.heard(text, ends: ends))
        edit? { _ in said }
        if final { stop() }
    }

    private nonisolated static func results(_ dictation: Dictation, generation: Int) -> @Sendable (SFSpeechRecognitionResult?, (any Error)?) -> Void {
        { result, error in
            let text = result?.bestTranscription.formattedString
            let final = result?.isFinal ?? false
            let ends = result?.endsSegment ?? false
            // Silence just ends it; any other failure says why instead of ending without a word.
            let failure = error.flatMap { OnDeviceSpeech.isSilence($0) ? nil : OnDeviceSpeech.unheard }
            let failed = error != nil
            Task { @MainActor in
                if let text { dictation.recognized(text, final: final, ends: ends, generation: generation) }
                guard failed, generation == dictation.generation else { return }
                dictation.failure = failure
                dictation.stop()
            }
        }
    }
}
