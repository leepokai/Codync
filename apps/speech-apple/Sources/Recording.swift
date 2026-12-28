import AVFoundation

/// A recording heard as if it were said into the microphone: for tests, and checks where nobody can speak.
public struct Recording: Sendable {
    private let url: URL

    public init(_ url: URL) { self.url = url }

    /// Hands `heard` its sound, then `quiet` seconds of silence, as `MicTap.pcm16k` does. `speed`: times the speaking
    /// speed; as fast as it's read without one.
    public func play(at speed: Double? = 1, quiet: TimeInterval, into heard: @escaping @Sendable (Data, Float) -> Void) async throws {
        let file = try AVAudioFile(forReading: url)
        let format = file.processingFormat
        let tap = MicTap.pcm16k(from: format, out: heard)
        let start = ContinuousClock.now, length = Double(file.length) / format.sampleRate + quiet
        var played = 0.0
        while played < length {
            guard let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 1024) else { return }
            if file.framePosition < file.length { try file.read(into: buffer) } else { buffer.silence() }
            tap(buffer, AVAudioTime(hostTime: 0))
            played += Double(buffer.frameLength) / format.sampleRate
            if let speed { try await Task.sleep(until: start + .seconds(played / speed)) }
        }
    }
}

private extension AVAudioPCMBuffer {
    /// Full of silence.
    func silence() {
        frameLength = frameCapacity
        for part in UnsafeMutableAudioBufferListPointer(mutableAudioBufferList) { part.mData?.initializeMemory(as: UInt8.self, repeating: 0, count: Int(part.mDataByteSize)) }
    }
}
