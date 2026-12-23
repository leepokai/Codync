import CodyncSpeech
import Speech

/// The recognizers this Mac uses, whichever they are.
struct Recognizers: Sendable {
    let catalog: SpeechCatalog
    /// Whether the user lets the app use the one that hears a language.
    var allowed: @Sendable (SpeechLanguage) async -> Bool = { _ in true }
    /// Gets a language's model onto the Mac, telling how much of it is here as it comes.
    var prepare: @Sendable (SpeechLanguage, @escaping @MainActor (Double?) -> Void) async throws -> Void = { _, _ in }
    let recognize: @Sendable (SpeechLanguage) -> SpeechListener.Recognize
    /// How much sound the one that hears a language takes in one go.
    var longest: @Sendable (SpeechLanguage) -> TimeInterval = { _ in .infinity }

    static var installed: Recognizers {
        Recognizers(
            catalog: catalog(hasNewest: hasNewest),
            allowed: { $0.engine == .speechRecognizer ? await OlderRecognizer.allowed() : true },
            prepare: { language, downloading in
                guard #available(macOS 26, *), language.engine != .speechRecognizer else { return }
                try await language.prepare(downloading: downloading)
            },
            recognize: { language in
                guard #available(macOS 26, *), language.engine != .speechRecognizer else { return OlderRecognizer.recognize(in: language.locale) }
                return language.recognize
            },
            longest: { $0.engine == .speechRecognizer ? OlderRecognizer.longest(in: $0.locale) : .infinity })
    }

    /// Apple's newer recognizers on a Mac that has the newest model (`SpeechTranscriber`), else the older one for every
    /// language. A Mac with Intel hasn't it: `DictationTranscriber` lists languages there, but can't install their models.
    static func catalog(hasNewest: Bool) -> SpeechCatalog {
        guard #available(macOS 26, *), hasNewest else { return SpeechCatalog([OlderRecognizer.languages]) }
        return .analyzer
    }

    private static var hasNewest: Bool {
        guard #available(macOS 26, *) else { return false }
        return SpeechTranscriber.isAvailable
    }
}
