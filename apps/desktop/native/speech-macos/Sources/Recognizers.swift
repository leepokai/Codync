import CodyncSpeech

/// The recognizers this macOS has, whichever they are.
struct Recognizers: Sendable {
    let catalog: SpeechCatalog
    /// Whether the user lets the app use them.
    var allowed: @Sendable () async -> Bool = { true }
    /// Gets a language's model onto the Mac, telling how much of it is here as it comes.
    var prepare: @Sendable (SpeechLanguage, @escaping @MainActor (Double?) -> Void) async throws -> Void = { _, _ in }
    let recognize: @Sendable (SpeechLanguage) -> SpeechListener.Recognize

    static var installed: Recognizers {
        guard #available(macOS 26, *) else { return beforeMacOS26 }
        return Recognizers(catalog: .analyzer, prepare: { try await $0.prepare(downloading: $1) }, recognize: { $0.recognize })
    }
}
