import AVFoundation
import Testing
@testable import CodyncSpeech

/// A microphone tap runs at the rate the hardware runs at: after the route changed while a reply was read aloud,
/// the node still names the old rate, and a tap at it ends the app. Formats only, no audio engine or session
/// (CoreAudio deadlocks test runs).
@Test func micTapFollowsTheHardwareRate() throws {
    let node = try #require(AVAudioFormat(standardFormatWithSampleRate: 48000, channels: 2))
    #expect(try MicTap.format(node: node, hardwareRate: 48000) === node)

    let tap = try MicTap.format(node: node, hardwareRate: 16000)
    #expect(tap.sampleRate == 16000)
    #expect(tap.channelCount == 2)
    #expect(tap.commonFormat == node.commonFormat)
    #expect(tap.isInterleaved == node.isInterleaved)

    // No usable input: the node or the hardware is at 0 Hz.
    #expect(throws: MicTap.Unavailable.self) { try MicTap.format(node: node, hardwareRate: 0) }
    #expect(throws: MicTap.Unavailable.self) { try MicTap.format(node: AVAudioFormat(), hardwareRate: 48000) }
}

/// An audio interface has the microphone in either of two inputs, or in the first of many.
@Test(arguments: [(1, 0), (2, 0), (2, 1), (4, 0), (16, 0)]) func aMicrophoneInAnAudioInterfaceIsHeard(inputs: Int, plugged: Int) async throws {
    let many = try #require(AVAudioChannelLayout(layoutTag: kAudioChannelLayoutTag_DiscreteInOrder | UInt32(inputs)))
    let format = inputs > 2 ? AVAudioFormat(standardFormatWithSampleRate: 48000, channelLayout: many)
        : try #require(AVAudioFormat(standardFormatWithSampleRate: 48000, channels: AVAudioChannelCount(inputs)))
    let sound = try #require(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 4800))
    sound.frameLength = 4800
    let channels = try #require(sound.floatChannelData)
    for input in 0..<inputs { for i in 0..<4800 { channels[input][i] = input == plugged ? 0.5 * sin(Float(i) * 0.05) : 0 } }

    let level = await withCheckedContinuation { heard in
        MicTap.pcm16k(from: format) { heard.resume(returning: $1) }(sound, AVAudioTime(hostTime: 0))
    }
    #expect(level > 0.5)
}
