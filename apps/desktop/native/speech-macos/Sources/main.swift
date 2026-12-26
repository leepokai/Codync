import CodyncSpeech
import Foundation

// codync-speech hears the microphone for the Mac app's dictation and calls (apps/desktop/src/main/speech.ts), and prints
// what's said as one JSON event a line (`Hearing`).
//   --locale zh-TW           the language picked in the call settings; without it, the system's
//   --pause 1.5              a quiet this many seconds long ends what's being said, for a call
//   --languages <setting>    prints the languages it hears, and the one of them that saved setting is, then exits
// SIGTERM closes the microphone and exits once the last words are out. A speech model still on its way goes on without
// it; SIGINT stops that. Hearing also ends when stdin closes (the app quit).

/// What follows `name` among the arguments.
func argument(_ name: String) -> String? {
    let arguments = CommandLine.arguments
    return arguments.firstIndex(of: name).flatMap { arguments.indices.contains($0 + 1) ? arguments[$0 + 1] : nil }
}

@MainActor func write(_ event: [String: Any]) {
    guard let line = try? JSONSerialization.data(withJSONObject: event) else { return }
    FileHandle.standardOutput.write(line + Data("\n".utf8))
}

/// Runs `handle` on signal `number`, instead of the system's way with it.
@MainActor func on(_ number: Int32, _ handle: @escaping @MainActor () -> Void) -> any DispatchSourceSignal {
    signal(number, SIG_IGN)
    let source = DispatchSource.makeSignalSource(signal: number, queue: .main)
    source.setEventHandler { MainActor.assumeIsolated(handle) }
    source.resume()
    return source
}

let microphone = ProcessInfo.processInfo.environment["CODYNC_SPEECH_AUDIO"].map { Microphone.playing(Recording(URL(filePath: $0))) } ?? .mac
let hearing = Hearing(.installed, microphone, write: write) { exit(0) }
let signals = [on(SIGTERM, hearing.finish), on(SIGINT, hearing.cancel)]

Task {
    guard let setting = argument("--languages") else {
        FileHandle.standardInput.readabilityHandler = { if $0.availableData.isEmpty { exit(0) } }
        return await hearing.start(in: argument("--locale"), pause: argument("--pause").flatMap(TimeInterval.init))
    }
    let catalog = Recognizers.installed.catalog
    var languages: [String: Any] = ["ids": await catalog.languages()]
    languages["picked"] = await catalog.listed(setting)
    write(languages)
    exit(0)
}
// Not dispatchMain(): it ends the main thread and drains the main queue on worker threads, where the
// MainActor checks in the handlers above trap.
RunLoop.main.run()
