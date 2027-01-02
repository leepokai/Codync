import CodyncKit
import Foundation
import Observation

/// A voice call with a bot. The account holds it (`AccountStore.call`), so it goes on whatever page the user turns to; `CallBar` shows it
/// there. What you say goes out as messages of the call, its final replies are read aloud, and the call ends as one titled line
/// ("Release plan · 00:16") that opens its conversation.
@MainActor
@Observable
final class Call: Identifiable {
    let id = UUID()
    let bot: BotReference
    let store: BotStore
    /// The engine that carries its audio.
    private(set) var session: (any VoiceEngine)?
    /// One line under the bar, e.g. why the call fell back to on-device voice.
    private(set) var notice: String?
    /// The call on the computer, which runs it.
    @ObservationIgnored private let link: CallLink
    /// Another engine than the call settings' own, in tests.
    @ObservationIgnored private let makeEngine: ((VoiceProvider?) -> any VoiceEngine)?
    @ObservationIgnored private let startedAt = Date.now
    /// When the current cloud engine started, for this month's minutes.
    @ObservationIgnored private var cloudStartedAt: Date?
    /// The call settings the current engine was built from.
    @ObservationIgnored private var engineChoice = ""
    /// `voice_call_started` went out for this call, and `voice_call_left_chat`.
    @ObservationIgnored private var reported = false
    @ObservationIgnored private(set) var leftChat = false
    /// Each engine's `voice_call_quality`.
    @ObservationIgnored private let quality = CallQuality()
    /// The bot's Live Activity showing the call.
    @ObservationIgnored private var activity: CallActivity?
    /// Hears how the engine is doing.
    @ObservationIgnored private var following: Task<Void, Never>?

    /// Starts the call; `hangUp` is what its Live Activity's button does.
    init(_ bot: BotReference, on store: BotStore, makeEngine: ((VoiceProvider?) -> any VoiceEngine)?, hangUp: @escaping @MainActor () -> Void) {
        self.bot = bot
        self.store = store
        self.makeEngine = makeEngine
        link = CallLink(model: store, botId: bot.botId, call: id.uuidString)
        if let named = store.bot(bot.botId) {
            activity = CallActivity(bot: named, computerId: store.computer.id, link: store.storage.botURL(bot),
                                    toggleMute: { [weak self] in self?.toggleMute() }, hangUp: hangUp)
        }
        begin(cloud: VoiceSettings.provider)
        follow()
    }

    var isSpeaking: Bool { session?.phase == .speaking }
    var isMuted: Bool { session?.muted == true }

    func toggleMute() { session?.muted.toggle() }

    /// Cuts what is being said short.
    func interrupt() { session?.interrupt() }

    /// Its bar stands on another page than its bot's chat.
    func showsElsewhere() {
        guard !leftChat else { return }
        leftChat = true
        Analytics.shared.capture(.voiceCallLeftChat)
    }

    /// Hangs up; the account lets go of it (`AccountStore.endCall`).
    func end() {
        following?.cancel()
        // First, so the connection outlives the engine: the end is sent after the engine's last lines.
        link.end(seconds: Int(Date.now.timeIntervalSince(startedAt)))
        session?.end()
        countCloudMinutes()
        store.endVoiceCall(id)
        quality.report()
        activity?.end()
    }

    /// After the call settings close: a different engine picked there takes over the call, which goes on.
    func switchEngine() {
        let provider = VoiceSettings.provider
        guard VoiceSettings.engineChoice(provider) != engineChoice else { return }
        countCloudMinutes()
        session?.end()
        notice = nil
        begin(cloud: provider)
    }

    // MARK: its engine

    /// How an engine is doing, as far as the call goes by it.
    private struct State: Equatable {
        let engine: ObjectIdentifier
        let phase: VoicePhase
        let isDownloading: Bool
        let isMuted: Bool

        @MainActor init(_ engine: any VoiceEngine) {
            self.engine = ObjectIdentifier(engine)
            phase = engine.phase
            isDownloading = engine.download != nil
            isMuted = engine.muted
        }
    }

    private func follow() {
        following = Task { [weak self] in
            // On the main actor without saying so: Xcode 26.6 crashes on the thunk it makes of a closure that does.
            for await state in Observations({ [weak self] in self?.session.map { State($0) } }) {
                guard let self, !Task.isCancelled else { return }
                if let state { engineChanged(state) }
            }
        }
    }

    private func engineChanged(_ state: State) {
        // Another one may have taken over since.
        guard let session, ObjectIdentifier(session) == state.engine else { return }
        quality.downloading(state.isDownloading)
        quality.phase(state.phase)
        activity?.phase(state.phase)
        activity?.muted(state.isMuted)
        // Counted once audio flows, so it names the engine the call ended up on.
        if state.phase.isActive, !reported {
            reported = true
            Analytics.shared.capture(.voiceCallStarted(session.analyticsName))
            store.callStarted(bot.botId, call: id.uuidString)
        }
        // A cloud engine that can't start or drops mid-call hands over to on-device voice.
        if case .failed(let message, _) = state.phase, let provider = session.provider {
            countCloudMinutes()
            notice = "\(provider.name) isn't available (\(message)). Using on-device voice."
            begin(cloud: nil)
        }
    }

    /// Starts the engine: a realtime provider on the key kept by the computer, or on-device speech.
    private func begin(cloud provider: VoiceProvider?) {
        // Picks up the computer's newest models for the next call; this one starts right away.
        if provider != nil, let client = store.client {
            Task { if let status = try? await client.voiceStatus() { VoiceSettings.remember(status) } }
        }
        engineChoice = VoiceSettings.engineChoice(provider)
        cloudStartedAt = provider == nil ? nil : .now
        let engine = makeEngine?(provider) ?? engine(provider)
        quality.begin(engine.analyticsName)
        (engine as? GeminiLiveEngine)?.onStall = { [quality] in quality.stalled() }
        (engine as? GeminiLiveEngine)?.onSearch = { [quality] in quality.search($0) }
        engine.onActivityChanged = { [weak engine, store, id, activity] active in
            if active {
                store.beginVoiceCall(id, hear: { [weak engine] cue in
                    engine?.hear(cue)
                    activity?.heard(cue)
                }, end: { [weak engine] in engine?.end() })
            } else {
                store.endVoiceCall(id)
            }
        }
        // A muted call stays muted on the engine that takes over.
        engine.muted = isMuted
        session = engine
        Task { await engine.start() }
    }

    private func engine(_ provider: VoiceProvider?) -> any VoiceEngine {
        let send: @MainActor @Sendable (String) -> Void = { [store, bot, id] in store.send($0, to: bot.botId, call: id.uuidString) }
        guard let provider else {
            Task { [link] in _ = try? await link.start("device") }
            return OnDeviceEngine(send: send)
        }
        let voice = VoiceSettings.voice(provider)
        guard VoiceSettings.isSpeechMode(provider) else {
            let model = VoiceSettings.model(provider)
            return switch provider {
            case .openAI: OpenAIRealtimeEngine(model: model, voice: voice, link: link)
            case .gemini: GeminiLiveEngine(model: model, voice: voice, googleSearch: VoiceSettings.googleSearch, link: link)
            }
        }
        let (hears, says) = (VoiceSettings.transcribeModel(provider), VoiceSettings.speechModel(provider))
        let client = { [store] () throws -> HostClient in
            guard let client = store.client else { throw VoiceError("Not connected to \(store.hostName).") }
            return client
        }
        // The computer keeps the call, though it carries no voice model.
        Task { [link] in _ = try? await link.start("speech", provider: provider) }
        return CloudSpeechEngine(provider: provider, speech: .init(
            transcribe: { try await VoiceSettings.inReadersScript(client().voiceTranscribe(provider, model: hears, wav: $0)) },
            speak: { try await client().voiceSpeak(provider, model: says, voice: voice, text: $0) },
            send: send
        ))
    }

    private func countCloudMinutes() {
        guard let provider = session?.provider, let since = cloudStartedAt else { return }
        VoiceUsage.add(seconds: Int(Date.now.timeIntervalSince(since)), for: provider)
        cloudStartedAt = nil
    }
}
