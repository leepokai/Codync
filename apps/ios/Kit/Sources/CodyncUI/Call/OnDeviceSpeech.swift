import AVFoundation
import CodyncKit
import CodyncSpeech
import Foundation

/// On-device speech as a call and dictation use it: the user's language, its model and the recognizer. Tests script
/// their own.
struct OnDeviceSpeech {
    /// The language to hear: the one in the call settings, or the phone's; nil when nothing hears any of them.
    var language: @MainActor () async -> SpeechLanguage?
    /// Gets a language's model onto the phone, telling how much of it is here as it comes.
    var prepare: @MainActor (SpeechLanguage, @escaping @MainActor (Double?) -> Void) async throws -> Void
    var recognize: @MainActor (SpeechLanguage) -> SpeechListener.Recognize
    var capture: @MainActor (AnalyticsEvent) -> Void = { Analytics.shared.capture($0) }

    static var live: OnDeviceSpeech {
        #if DEBUG
        if let standIn = SpeechStandIn.current { return standIn.speech }
        #endif
        return OnDeviceSpeech(
            language: { await SpeechCatalog.analyzer.language(setting: UserDefaults.standard.string(forKey: OnDeviceEngine.languageKey)) },
            prepare: { try await $0.prepare(downloading: $1) },
            recognize: { $0.recognize })
    }

    /// The language to hear, its model on the phone. `downloading` runs while that's on its way, the first time. Throws a
    /// `SpeechFailure`, or `CancellationError` once the task is cancelled, which stops the download.
    @MainActor
    func ready(downloading: @escaping @MainActor (SpeechDownload) -> Void) async throws -> SpeechLanguage {
        guard let language = await language() else { throw SpeechFailure.language }
        let name = Self.name(of: language.id)
        var startedAt: Date?
        func report(_ outcome: AnalyticsEvent.SpeechDownload) {
            guard let startedAt else { return }
            capture(.speechModelDownload(engine: language.engine.rawValue, outcome, seconds: Int(Date.now.timeIntervalSince(startedAt))))
        }
        do {
            try await prepare(language) { share in
                startedAt = startedAt ?? .now
                downloading(SpeechDownload(language: name, share: share))
            }
        } catch {
            report((error as? SpeechFailure).map { .failed($0.rawValue) } ?? .cancelled)
            throw error
        }
        report(.installed)
        return language
    }

    /// Speech is over, or couldn't go on: for analytics.
    @MainActor
    func ended(_ use: AnalyticsEvent.SpeechUse, by engine: SpeechEngine?, _ failure: SpeechFailure?, lastWordsMissing: Bool) {
        capture(.onDeviceSpeech(use, engine: engine?.rawValue, failure: failure?.rawValue, lastWordsMissing: lastWordsMissing))
    }

    /// The call settings' languages: the system's, then every one the phone hears, by name; and which of them is `saved`,
    /// the system's when nothing hears that anymore. One that takes a newer iPhone is listed only while it's the saved one.
    static func languages(saved: String, in catalog: SpeechCatalog = .analyzer) async -> (options: [(id: String, label: String)], picked: String) {
        let picked = await catalog.listed(saved)
        let ids = Set(await catalog.languages()).union([picked].compactMap(\.self))
        let named = ids.map(option).sorted { $0.label.localizedStandardCompare($1.label) == .orderedAscending }
        return ([option("")] + named, picked ?? "")
    }

    /// The settings' row for a language ("": the system's).
    static func option(_ id: String) -> (id: String, label: String) { (id, id.isEmpty ? "System" : name(of: id)) }

    /// A language's name, in the app's.
    private static func name(of id: String) -> String {
        AppLanguage.locale(preference: AppLanguage.preference(), systemIsChinese: AppLanguage.systemIsChinese())
            .localizedString(forIdentifier: id) ?? id
    }
}

/// A language's speech model on its way onto the phone; until it's here nothing can be heard.
struct SpeechDownload: Equatable {
    /// The language's name.
    let language: String
    /// How much of it is here, 0…1; nil until that's known.
    let share: Double?

    /// A call's line: "Getting English (United States) speech ready… 42%".
    var line: String { counted(L10n.fill(L10n.tr("Getting {language} speech ready…"), ["language": language])) }

    /// The dictation pill's, whose row has no room for words: "42%".
    var percent: String { "\(Int((share ?? 0) * 100))%" }

    /// What VoiceOver reads there: "Getting ready… 42%".
    var label: String { counted(Self.waiting) }

    /// The message box's own words meanwhile, where what's said will go.
    static var waiting: String { L10n.tr("Getting ready…") }

    private func counted(_ text: String) -> String { share == nil ? text : "\(text) \(percent)" }
}

extension SpeechFailure {
    /// What the user is told, and what helps.
    func message(in use: AnalyticsEvent.SpeechUse) -> String {
        switch self {
        case .microphoneAccess where use == .call: "Allow the microphone for Codync in Settings to talk to your bots."
        case .microphoneAccess: "Allow microphone access in Settings to dictate."
        case .microphone: "The microphone isn't available."
        case .language: "This device can't recognize this language by itself. Pick OpenAI or Gemini for voice."
        case .offline: "Speech for this language has to be downloaded once. Connect to the internet, then try again."
        case .download: "Couldn't download speech for this language. Try again in a few minutes."
        case .recognition: "Speech recognition stopped working. Try again, or pick OpenAI or Gemini for voice."
        }
    }
}

/// Opens the phone's microphone, for dictation and an on-device call alike.
enum PhoneMicrophone {
    /// Starts it on `engine`, handing `heard` 16 kHz mono PCM16 and its level, 0…1.
    @MainActor
    static func start(on engine: AVAudioEngine, _ heard: @escaping @Sendable (Data, Float) -> Void) throws {
        #if DEBUG
        if let standIn = SpeechStandIn.current { return standIn.speak(to: heard) }
        #endif
        try engine.startMicrophone(heard)
    }
}
