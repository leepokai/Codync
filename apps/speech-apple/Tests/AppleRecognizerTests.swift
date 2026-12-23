#if os(macOS)
import Foundation
import Testing
@testable import CodyncSpeech

/// Apple's own recognizers, on speech the Mac says into a file. They need macOS 26 and a computer that has them (a
/// virtual Mac doesn't), so these run on the developer's Mac and skip elsewhere.
@Suite(.serialized, .enabled { await Speech.isHeardHere })
@MainActor struct AppleRecognizerTests {
    @Test(arguments: [
        ("en-US", "Samantha", "Please run the tests again, then tell me what failed.", "Please run the tests again, then tell me what failed."),
        ("zh-TW", "Meijia", "請幫我把測試重新跑一次，然後告訴我結果。", "請幫我把測試重新跑一次，然後告訴我結果。"),
    ])
    func whatIsSaidComesOutPunctuated(language: String, voice: String, says: String, shown: String) async throws {
        guard #available(macOS 26, *) else { return }
        #expect(try await heard(Speech(says, voice: voice), language) == [shown])
    }

    /// The languages SpeechTranscriber lacks are heard by the system dictation's models, through the same listener.
    @Test func theFallbackRecognizerHearsToo() async throws {
        guard #available(macOS 26, *) else { return }
        let dictation = SpeechLanguage(id: "en-US", engine: .dictationTranscriber, locale: Locale(identifier: "en_US"), script: nil)
        let said = try await heard(Speech("Please look at it again and tell me what failed.", voice: "Samantha"), in: dictation)
        #expect(said.first?.contains("look at it again and tell me what failed") == true)
    }

    /// Two sentences with a pause between them are sent one at a time, at speaking speed, each whole.
    @Test func aCallSendsEachSentenceAfterItsPause() async throws {
        guard #available(macOS 26, *) else { return }
        let speech = try await Speech("Run the tests again.[[slnc 2500]]Then fix the parser.", voice: "Samantha")
        let said = try await heard(speech, in: #require(await SpeechCatalog.analyzer.language(setting: "en-US")), pause: 1.5)
        #expect(said == ["Run the tests again.", "Then fix the parser."])
    }

    @available(macOS 26, *)
    private func heard(_ speech: Speech, _ language: String) async throws -> [String] {
        try await heard(speech, in: #require(await SpeechCatalog.analyzer.language(setting: language)))
    }

    /// What a listener says of `speech`; with a `pause`, played as fast as it's said.
    @available(macOS 26, *)
    private func heard(_ speech: Speech, in language: SpeechLanguage, pause: TimeInterval? = nil) async throws -> [String] {
        try await language.prepare { _ in }
        var said: [String] = []
        let listener = SpeechListener(language, recognize: language.recognize, pause: { pause }) {
            if case .said(let text) = $0 { said.append(text) }
        }
        try await speech.play(at: pause == nil ? nil : 1) { listener.hear($0, level: $1) }
        await listener.finish()
        return said
    }
}

/// Speech made on this Mac, heard the way a microphone gives it.
private struct Speech {
    private let url = FileManager.default.temporaryDirectory.appending(path: "\(UUID().uuidString).wav")

    static var isHeardHere: Bool {
        get async {
            guard #available(macOS 26, *) else { return false }
            return await SpeechCatalog.analyzer.language(setting: "en-US")?.engine == .speechTranscriber
        }
    }

    init(_ text: String, voice: String) async throws {
        let say = Process()
        say.executableURL = URL(filePath: "/usr/bin/say")
        // A microphone opens before the first word.
        say.arguments = ["-v", voice, "-o", url.path, "--data-format=LEI16@22050", "[[slnc 700]]" + text]
        try say.run()
        await Task.detached { say.waitUntilExit() }.value
    }

    /// Once, and it's gone.
    func play(at speed: Double?, into heard: @escaping @Sendable (Data, Float) -> Void) async throws {
        defer { try? FileManager.default.removeItem(at: url) }
        try await Recording(url).play(at: speed, quiet: 1.5, into: heard)
    }
}
#endif
