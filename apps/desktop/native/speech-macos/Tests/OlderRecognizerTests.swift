import AVFoundation
import Testing
@testable import codync_speech

/// The older recognizer misses words where a voice starts or ends right with the sound: it hears quiet before and after.
@Test func quietSurroundsWhatIsSaid() async {
    let (sound, microphone) = AsyncStream.makeStream(of: Data.self)
    microphone.yield(Data([1, 0]))
    microphone.finish()
    var heard: [Int16] = []
    await OlderRecognizer.feed(sound, before: 2.5) { heard += UnsafeBufferPointer(start: $0.int16ChannelData?[0], count: Int($0.frameLength)) }
    #expect(heard == Array(repeating: 0, count: 40_000) + [1] + Array(repeating: 0, count: 8000))
}
