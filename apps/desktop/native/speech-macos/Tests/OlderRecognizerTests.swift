import AVFoundation
import Testing
@testable import codync_speech

/// The older recognizer misses words where a voice starts or ends right with the sound: it hears quiet before and after.
@Test(arguments: [(OlderRecognizer.Place.servers, 40_000), (.mac, 8000)]) func quietSurroundsWhatIsSaid(place: OlderRecognizer.Place, before: Int) async {
    let (sound, microphone) = AsyncStream.makeStream(of: Data.self)
    microphone.yield(Data([1, 0]))
    microphone.finish()
    var heard: [Int16] = []
    await OlderRecognizer.feed(sound, at: place) { heard += UnsafeBufferPointer(start: $0.int16ChannelData?[0], count: Int($0.frameLength)) }
    #expect(heard == Array(repeating: 0, count: before) + [1] + Array(repeating: 0, count: 8000))
}

/// Apple's servers hear nothing after a minute: the longest stretch and the quiet around it are shorter. On the Mac itself
/// nothing is cut.
@Test func appleServersNeverGetAMinuteInOneGo() {
    #expect(OlderRecognizer.Place.servers.longest + OlderRecognizer.Place.servers.quiet + 0.5 < 60)
    #expect(OlderRecognizer.Place.mac.longest == .infinity)
}
