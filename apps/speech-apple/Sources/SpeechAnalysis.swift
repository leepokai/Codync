@preconcurrency import AVFoundation
import Speech

/// Recognition with `SpeechAnalyzer`, all on the device.
@available(macOS 26, *)
extension SpeechLanguage {
    /// A `SpeechListener.Recognize` for this language, whose model is ready (`prepare`).
    @Sendable public func recognize(_ sound: AsyncStream<Data>) -> AsyncThrowingStream<SpeechResult, any Error> {
        AsyncThrowingStream { results in
            let analysis = Task {
                do {
                    try await analyze(sound) { results.yield($0) }
                    results.finish()
                } catch {
                    results.finish(throwing: error)
                }
            }
            results.onTermination = { _ in analysis.cancel() }
        }
    }

    /// The module that hears this language: the model to install, and the results to read.
    var module: any SpeechModule {
        switch engine {
        case .speechTranscriber: SpeechTranscriber(locale: locale, preset: .progressiveTranscription)
        case .dictationTranscriber, .speechRecognizer: DictationTranscriber(locale: locale, preset: .progressiveLongDictation)
        }
    }

    private func analyze(_ sound: AsyncStream<Data>, heard: @escaping @Sendable (SpeechResult) -> Void) async throws {
        let module = module
        // Kept a while after use: the next stretch, or the next dictation, starts at once.
        let analyzer = SpeechAnalyzer(modules: [module], options: .init(priority: .userInitiated, modelRetention: .lingering))
        guard let format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [module], considering: MicTap.format)
        else { throw SpeechFailure.language }
        try await runTogether(reading: { try await Self.read(module, heard) }, feeding: { try await Self.feed(sound, to: analyzer, in: format) })
    }

    private static func feed(_ sound: AsyncStream<Data>, to analyzer: SpeechAnalyzer, in format: AVAudioFormat) async throws {
        let (inputs, input) = AsyncStream.makeStream(of: AnalyzerInput.self)
        try await analyzer.prepareToAnalyze(in: format)
        try await analyzer.start(inputSequence: inputs)
        let converter = format == MicTap.format ? nil : AVAudioConverter(from: MicTap.format, to: format)
        for await pcm in sound {
            guard let heard = MicTap.buffer(pcm), let buffer = converter == nil ? heard : converter?.converted(heard)
            else { continue }
            input.yield(AnalyzerInput(buffer: buffer))
        }
        input.finish()
        if Task.isCancelled { return await analyzer.cancelAndFinishNow() }
        try await analyzer.finalizeAndFinishThroughEndOfInput()
    }

    private static func read(_ module: some SpeechModule, _ heard: @Sendable (SpeechResult) -> Void) async throws {
        for try await result in module.results {
            let text = switch result {
            case let result as SpeechTranscriber.Result: result.text
            case let result as DictationTranscriber.Result: result.text
            default: AttributedString()
            }
            heard(SpeechResult(text: String(text.characters), isFinal: result.isFinal))
        }
    }
}

/// Reads a recognizer's results to their end while its sound is fed. Once the results end, or one of the two fails, the
/// other stops at once: sound comes for as long as the microphone is open.
func runTogether(reading: @escaping @Sendable () async throws -> Void, feeding: @escaping @Sendable () async throws -> Void) async throws {
    try await withThrowingTaskGroup(of: Bool.self) { group in
        group.addTask { try await reading(); return true }
        group.addTask { try await feeding(); return false }
        while let isOver = try await group.next(), !isOver {}
        group.cancelAll()
    }
}
