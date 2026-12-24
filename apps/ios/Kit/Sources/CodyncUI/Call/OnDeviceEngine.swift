import AVFoundation
import CodyncKit
import CodyncSpeech
import NaturalLanguage
import Observation
import os

private let log = Logger(subsystem: "com.pokai.Codync", category: "Call")

/// A hands-free voice loop with one bot, all on the phone: speech is transcribed on device,
/// sent as an ordinary message, and the bot's final replies are read aloud. The host sees text only.
@MainActor
@Observable
final class OnDeviceEngine: VoiceEngine {
    private(set) var phase: VoicePhase = .starting {
        didSet { onActivityChanged?(!ended && phase.holdsCall) }
    }
    var provider: VoiceProvider? { nil }
    /// Keep the transport attached while audio is active, even without a visible UI update.
    @ObservationIgnored var onActivityChanged: ((Bool) -> Void)?
    /// The language's speech model on its way, the first time: the call starts once it's here.
    private(set) var download: SpeechDownload?
    /// Microphone loudness, 0…1, while listening.
    private(set) var level: Float = 0
    var muted = false {
        didSet {
            guard muted != oldValue, phase == .listening else { return }
            if muted { stopListening() } else { listen() }
        }
    }

    private let speech: OnDeviceSpeech
    private let microphone: Microphone
    private let send: (String) -> Void
    /// Created when the call starts: touching the audio system starts it.
    @ObservationIgnored private lazy var engine = AVAudioEngine()
    /// Gets the language ready; hanging up stops it.
    private var preparing: Task<SpeechLanguage, any Error>?
    /// The language being spoken, once it's ready.
    private var language: SpeechLanguage?
    /// Hears the open microphone.
    private var listener: SpeechListener?
    /// Why the call gave up.
    private var failure: SpeechFailure?
    /// Something was sent without its last words.
    private var lastWordsMissing = false
    private let synthesizer = AVSpeechSynthesizer()
    private var speechDone: SpeechDone?
    private var ended = false
    private var events: AudioSessionEvents?
    /// Replies and notices that came while another app had the audio, said once it's back.
    private var unsaid: [String] = []

    /// Call settings (the gear), kept across calls.
    nonisolated static let pauseKey = "callPause"
    static let rateKey = "callRate"
    /// On-device recognition language (a locale identifier); empty follows the system.
    nonisolated static let languageKey = "callLanguage"

    /// A pause this many seconds long ends what you're saying and sends it.
    nonisolated static var pause: TimeInterval {
        let seconds = UserDefaults.standard.double(forKey: pauseKey)
        return seconds > 0 ? seconds : 1.5
    }

    /// The phone's microphone as a call uses it. Tests script their own.
    struct Microphone {
        /// Whether the user lets the app record.
        var allowed: @MainActor () async -> Bool = { await AVAudioApplication.requestRecordPermission() }
        /// Takes the phone's audio for the call.
        var activate: @MainActor () throws -> Void = { try CallAudioSession.activate() }
        var open: @MainActor (AVAudioEngine, @escaping @Sendable (Data, Float) -> Void) throws -> Void = {
            try PhoneMicrophone.start(on: $0, $1)
        }
    }

    init(speech: OnDeviceSpeech = .live, microphone: Microphone = Microphone(), send: @escaping (String) -> Void) {
        self.speech = speech
        self.microphone = microphone
        self.send = send
        let done = SpeechDone { [weak self] in Task { @MainActor in self?.finishedSpeaking() } }
        synthesizer.delegate = done
        speechDone = done
    }

    func start() async {
        guard await microphone.allowed() else { return fail(.microphoneAccess) }
        guard !ended else { return }
        let preparing = Task { [speech] in try await speech.ready { [weak self] in self?.download = $0 } }
        self.preparing = preparing
        let ready = await preparing.result
        download = nil
        guard !ended else { return }
        do {
            language = try ready.get()
            try microphone.activate()
        } catch {
            return fail(error as? SpeechFailure ?? .microphone)
        }
        // A route change (AirPods) stops the microphone: it goes on with the new one, the words so far kept.
        events = AudioSessionEvents(engine: engine, interrupted: { [weak self] in self?.interrupted($0) },
                                    reconfigured: { [weak self] in
            guard let self, let listener = self.listener, !self.engine.isRunning else { return }
            self.openMicrophone(for: listener)
        })
        listen()
    }

    /// Back from an interruption (it ended, or the user tapped the call's line): what came meanwhile is said, then
    /// listening again.
    func resume() {
        guard !ended, phase == .interrupted else { return }
        try? microphone.activate()
        listen()
        guard !unsaid.isEmpty else { return }
        let waiting = unsaid.joined(separator: "\n\n")
        unsaid.removeAll()
        speak(reply: waiting)
    }

    func interrupted(_ change: AudioInterruption) {
        guard !ended else { return }
        switch change {
        case .began:
            guard phase.isActive else { return }
            stopListening()
            synthesizer.stopSpeaking(at: .immediate)
            phase = .interrupted
        case .ended(let shouldResume):
            if shouldResume { resume() }
        }
    }

    func end() {
        guard !ended else { return }
        ended = true
        onActivityChanged?(false)
        preparing?.cancel()
        events?.stop()
        events = nil
        stopListening()
        synthesizer.stopSpeaking(at: .immediate)
        CallAudioSession.release()
        if language != nil || failure != nil {
            speech.ended(.call, by: language?.engine, failure, lastWordsMissing: lastWordsMissing)
        }
    }

    /// Reads a reply aloud (the bot's final message), pausing the microphone meanwhile.
    func speak(reply markdown: String) {
        let text = SpokenText.from(markdown)
        guard !ended, !text.isEmpty else { return }
        if phase == .interrupted { return unsaid.append(markdown) }
        guard phase.isActive else { return }
        stopListening()
        phase = .speaking
        let utterance = AVSpeechUtterance(string: text)
        utterance.voice = Self.voice(for: text)
        let rate = UserDefaults.standard.float(forKey: Self.rateKey)
        utterance.rate = rate > 0 ? rate : AVSpeechUtteranceDefaultSpeechRate
        synthesizer.speak(utterance)
    }

    func announce(_ notice: String) { speak(reply: notice) }

    /// Cuts the reply short and goes back to listening.
    func interrupt() {
        guard phase == .speaking else { return }
        synthesizer.stopSpeaking(at: .immediate)
        listen()
    }

    // MARK: listening

    private func listen() {
        phase = .listening
        guard !muted, !ended, let language else { return }
        let listener = SpeechListener(language, recognize: speech.recognize(language), pause: { Self.pause }) { [weak self] in self?.heard($0) }
        self.listener = listener
        openMicrophone(for: listener)
    }

    private func openMicrophone(for listener: SpeechListener) {
        do {
            try microphone.open(engine) { listener.hear($0, level: $1) }
        } catch {
            log.error("microphone: \(error.localizedDescription, privacy: .public)")
            fail(.microphone)
        }
    }

    private func stopListening() {
        guard let listener else { return }
        self.listener = nil
        listener.cancel()
        engine.stopMicrophone()
        level = 0
    }

    private func heard(_ event: SpeechListener.Event) {
        switch event {
        case .started, .heard: break
        case .level(let level): self.level = level
        // Listening goes on while the bot works: more messages fold into its next turn.
        case .said(let words): send(words)
        case .lastWordsMissing: lastWordsMissing = true
        case .failed(let failure): fail(failure)
        }
    }

    private func finishedSpeaking() {
        guard phase == .speaking else { return }
        listen()
    }

    private func fail(_ failure: SpeechFailure) {
        self.failure = failure
        stopListening()
        let kind: VoiceFailureKind = switch failure {
        case .microphoneAccess, .microphone: .microphone
        case .offline, .download: .connection
        case .language, .recognition: .provider
        }
        phase = .failed(failure.message(in: .call), kind)
    }

    // MARK: voice

    /// A voice in the reply's own language (replies may be English while the phone is in Chinese).
    private static func voice(for text: String) -> AVSpeechSynthesisVoice? {
        guard let language = NLLanguageRecognizer.dominantLanguage(for: text) else { return nil }
        let code = switch language {
        case .traditionalChinese: "zh-TW"
        case .simplifiedChinese: "zh-CN"
        default: language.rawValue
        }
        let voices = AVSpeechSynthesisVoice.speechVoices().filter { $0.language.hasPrefix(code) }
        // Prefer the phone's own region for the language, then the best quality installed.
        let preferred = voices.filter { $0.language == Locale.current.identifier(.bcp47) }
        return (preferred.isEmpty ? voices : preferred).max { $0.quality.rawValue < $1.quality.rawValue }
    }
}

/// Synthesizer delegate: a finished utterance hands back to listening. Cancelled ones don't.
private final class SpeechDone: NSObject, AVSpeechSynthesizerDelegate, Sendable {
    let onFinish: @Sendable () -> Void

    init(onFinish: @escaping @Sendable () -> Void) { self.onFinish = onFinish }

    func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) {
        onFinish()
    }
}
