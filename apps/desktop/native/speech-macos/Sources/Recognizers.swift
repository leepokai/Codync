import CodyncSpeech
import Speech

/// The recognizers this macOS has, whichever they are.
struct Recognizers: Sendable {
    let catalog: SpeechCatalog
    /// Whether the user lets the app use the one that hears a language.
    var allowed: @Sendable (SpeechLanguage) async -> Bool = { _ in true }
    /// Gets a language's model onto the Mac, telling how much of it is here as it comes.
    var prepare: @Sendable (SpeechLanguage, @escaping @MainActor (Double?) -> Void) async throws -> Void = { _, _ in }
    let recognize: @Sendable (SpeechLanguage) -> SpeechListener.Recognize

    static var installed: Recognizers {
        Recognizers(
            catalog: languages,
            allowed: { $0.engine == .speechRecognizer ? await OlderRecognizer.allowed() : true },
            prepare: { language, downloading in
                guard #available(macOS 26, *), language.engine != .speechRecognizer else { return }
                try await language.prepare(downloading: downloading)
            },
            recognize: { language in
                guard #available(macOS 26, *), language.engine != .speechRecognizer else { return OlderRecognizer.recognize(in: language.locale) }
                return language.recognize
            })
    }

    private static var languages: SpeechCatalog {
        guard #available(macOS 26, *) else { return SpeechCatalog([OlderRecognizer.languages]) }
        // Without the newest model, as on a Mac with Intel, Apple's newer recognizers have fewer languages.
        return SpeechTranscriber.isAvailable ? .analyzer : .analyzer.then(OlderRecognizer.languages)
    }
}
