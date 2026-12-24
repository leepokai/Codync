@preconcurrency import AVFoundation

/// The microphone's sound as speech recognition takes it, here and at the providers: 16 kHz mono PCM16.
public enum MicTap {
    /// Bytes per second of what `pcm16k` hands out.
    public static let bytesPerSecond = 16000 * 2

    static let format = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 16000, channels: 1, interleaved: true)!

    struct Unavailable: LocalizedError {
        var errorDescription: String? { "no microphone is available right now" }
    }

    /// The microphone's format for a tap: the node's, at the hardware's rate (the node's input side, which the
    /// tap is checked against). A tap at any other rate raises an exception that ends the app, and after the route
    /// changed (the speaker, AirPods) while the engine was stopped, the node's output side still names the old
    /// rate. With no usable input (no microphone, a route change, an interruption) it's 0 Hz: throws instead.
    public static func format(of input: AVAudioInputNode) throws -> AVAudioFormat {
        try format(node: input.outputFormat(forBus: 0), hardwareRate: input.inputFormat(forBus: 0).sampleRate)
    }

    static func format(node: AVAudioFormat, hardwareRate: Double) throws -> AVAudioFormat {
        guard node.sampleRate > 0, node.channelCount > 0, hardwareRate > 0 else { throw Unavailable() }
        guard node.sampleRate != hardwareRate else { return node }
        var description = node.streamDescription.pointee
        description.mSampleRate = hardwareRate
        guard let format = AVAudioFormat(streamDescription: &description, channelLayout: node.channelLayout) else {
            throw Unavailable()
        }
        return format
    }

    /// Microphone → 16 kHz mono PCM16 (little-endian) with a loudness level, 0…1. The block runs on the audio thread.
    public static func pcm16k(from format: AVAudioFormat, out: @escaping @Sendable (Data, Float) -> Void) -> AVAudioNodeTapBlock {
        let converter = AVAudioConverter(from: format, to: Self.format)
        // An audio interface has the microphone in its first input or its second, and may have many more: by itself the
        // converter takes only the first of two, and none of more.
        if format.channelCount > 2 { converter?.channelMap = [0] } else { converter?.downmix = true }
        return { buffer, _ in
            guard let converted = converter?.converted(buffer), let samples = converted.int16ChannelData?[0] else { return }
            let n = Int(converted.frameLength)
            var sum: Float = 0
            for i in 0..<n {
                let v = Float(samples[i]) / 32768
                sum += v * v
            }
            // -50 dB (quiet room) … 0 dB mapped to 0…1.
            let db = 10 * log10(max(sum / Float(n), 1e-10))
            out(Data(bytes: samples, count: n * 2), min(1, max(0, (db + 50) / 50)))
        }
    }

    /// What `pcm16k` handed out, as a buffer again.
    public static func buffer(_ pcm: Data) -> AVAudioPCMBuffer? {
        let frames = AVAudioFrameCount(pcm.count / 2)
        guard frames > 0, let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frames),
              let samples = buffer.int16ChannelData?[0] else { return nil }
        buffer.frameLength = frames
        pcm.withUnsafeBytes { UnsafeMutableRawPointer(samples).copyMemory(from: $0.baseAddress!, byteCount: Int(frames) * 2) }
        return buffer
    }

    /// 16 kHz mono PCM16 wrapped in a WAV header.
    public static func wav(_ pcm: Data) -> Data {
        var out = Data()
        func le<T: FixedWidthInteger>(_ v: T) { withUnsafeBytes(of: v.littleEndian) { out.append(contentsOf: $0) } }
        out.append(contentsOf: Array("RIFF".utf8)); le(UInt32(36 + pcm.count))
        out.append(contentsOf: Array("WAVEfmt ".utf8)); le(UInt32(16)); le(UInt16(1)); le(UInt16(1))
        le(UInt32(16000)); le(UInt32(32000)); le(UInt16(2)); le(UInt16(16))
        out.append(contentsOf: Array("data".utf8)); le(UInt32(pcm.count))
        return out + pcm
    }
}

extension AVAudioEngine {
    /// Starts the microphone, handing `heard` what it hears as `MicTap.pcm16k` does. Again after the engine stopped for
    /// another route (AirPods): the hardware's format may be a new one.
    public func startMicrophone(_ heard: @escaping @Sendable (Data, Float) -> Void) throws {
        inputNode.removeTap(onBus: 0)
        let format = try MicTap.format(of: inputNode)
        inputNode.installTap(onBus: 0, bufferSize: 2048, format: format, block: MicTap.pcm16k(from: format, out: heard))
        prepare()
        try start()
    }

    /// Only a running engine is touched: its `inputNode` starts the audio system, whose start can time out and end the
    /// process on a busy simulator. A tap left on a stopped engine goes when the microphone starts again.
    public func stopMicrophone() {
        guard isRunning else { return }
        inputNode.removeTap(onBus: 0)
        stop()
    }
}

extension AVAudioConverter {
    /// The next `buffer` of a sound; nil while the converter has too little to give any.
    func converted(_ buffer: AVAudioPCMBuffer) -> AVAudioPCMBuffer? {
        let capacity = AVAudioFrameCount(Double(buffer.frameLength) * outputFormat.sampleRate / inputFormat.sampleRate) + 32
        guard let converted = AVAudioPCMBuffer(pcmFormat: outputFormat, frameCapacity: capacity) else { return nil }
        var given = false
        var error: NSError?
        convert(to: converted, error: &error) { _, status in
            if given {
                status.pointee = .noDataNow
                return nil
            }
            given = true
            status.pointee = .haveData
            return buffer
        }
        return converted.frameLength > 0 ? converted : nil
    }
}
