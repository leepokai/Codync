import Foundation
import Testing
@testable import CodyncSpeech

private struct Broken: Error {}

/// A recognition that fails, or that the system ends, is over at once. Its sound goes on for as long as the microphone is
/// open: waiting for that would look like listening and write nothing.
@Test func aRecognitionThatStopsDoesntWaitForItsSound() async {
    #expect(await outcome(reading: { throw Broken() }, feeding: untilStopped) == "failed")
    #expect(await outcome(reading: untilStopped, feeding: { throw Broken() }) == "failed")
    #expect(await outcome(reading: {}, feeding: untilStopped) == "ended")
}

/// The sound ends first, at a pause or a stop, and the last words come after it.
@Test func theLastResultsAreReadAfterTheSound() async {
    let (results, result) = AsyncStream.makeStream(of: SpeechResult.self)
    let read = Task {
        await outcome(reading: {
            for await last in results where last.isFinal { return }
            throw Broken()
        }, feeding: {})
    }
    try? await Task.sleep(for: .milliseconds(50))
    result.yield(SpeechResult(text: "Run the tests.", isFinal: true))
    #expect(await read.value == "ended")
}

/// A microphone nobody closes, or results that don't come.
@Sendable private func untilStopped() async {
    for await _ in AsyncStream.makeStream(of: Data.self).stream {}
}

/// How the two ended together, or "still running" after 2 s.
private func outcome(reading: @escaping @Sendable () async throws -> Void, feeding: @escaping @Sendable () async throws -> Void) async -> String {
    let run = Task { try await runTogether(reading: reading, feeding: feeding) }
    let limit = Task {
        try await Task.sleep(for: .seconds(2))
        run.cancel()
    }
    defer { limit.cancel() }
    let result = await run.result
    if run.isCancelled { return "still running" }
    if case .failure = result { return "failed" }
    return "ended"
}
