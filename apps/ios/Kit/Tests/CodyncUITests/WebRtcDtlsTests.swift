import Foundation
import Testing
@preconcurrency import WebRTC
@testable import CodyncUI

@Suite struct WebRtcDtlsTests {
/// Two libwebrtc peers after `WebRtcSupport.prepare()` agree on DTLS 1.3 (`FEFC`) with the hybrid ML-KEM
/// handshake (`X25519MLKEM768`, which adds ~1.1 KB per flight over classical X25519).
@MainActor @Test func webRtcNegotiatesPostQuantumDtls13() async throws {
    let factory = ScreenSession.factory
    let config = RTCConfiguration()
    config.sdpSemantics = .unifiedPlan
    let constraints = RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil)

    let (aCandidates, aCandidateSink) = AsyncStream<RTCIceCandidate>.makeStream()
    let (bCandidates, bCandidateSink) = AsyncStream<RTCIceCandidate>.makeStream()
    let (opened, openSink) = AsyncStream<Void>.makeStream()

    let aBridge = PeerBridge(candidates: aCandidateSink, opened: openSink)
    let bBridge = PeerBridge(candidates: bCandidateSink, opened: nil)
    let a = try #require(factory.peerConnection(with: config, constraints: constraints, delegate: aBridge))
    let b = try #require(factory.peerConnection(with: config, constraints: constraints, delegate: bBridge))

    let forwardA = Task { for await candidate in aCandidates { try? await b.add(candidate) } }
    let forwardB = Task { for await candidate in bCandidates { try? await a.add(candidate) } }
    defer {
        aCandidateSink.finish()
        bCandidateSink.finish()
        openSink.finish()
        forwardA.cancel()
        forwardB.cancel()
        a.close()
        b.close()
    }

    let channel = try #require(a.dataChannel(forLabel: "pq-test", configuration: RTCDataChannelConfiguration()))
    channel.delegate = aBridge

    let offer = try await a.offer(for: constraints)
    try await a.setLocalDescription(offer)
    try await b.setRemoteDescription(offer)
    let answer = try await b.answer(for: constraints)
    try await b.setLocalDescription(answer)
    try await a.setRemoteDescription(answer)

    var iterator = opened.makeAsyncIterator()
    _ = await iterator.next()

    let report = await a.statistics()
    let transport = try #require(report.statistics.values.first { $0.type == "transport" })
    let tlsVersion = transport.values["tlsVersion"] as? String
    let bytesSent = (transport.values["bytesSent"] as? NSNumber)?.intValue ?? 0
    let bytesReceived = (transport.values["bytesReceived"] as? NSNumber)?.intValue ?? 0
    #expect(tlsVersion == "FEFC", "Expected DTLS 1.3 (FEFC), got \(tlsVersion ?? "nil")")
    // Classical DTLS 1.3 handshake is ~1000 B each way; X25519MLKEM768 adds 1184 B pk + 1088 B ct (~2100 B each way).
    #expect(bytesSent > 1800 && bytesReceived > 1800, "Expected PQ handshake sizes (>1800 B), got sent=\(bytesSent) recv=\(bytesReceived)")
}
}

private final class PeerBridge: NSObject, RTCPeerConnectionDelegate, RTCDataChannelDelegate, Sendable {
    let candidates: AsyncStream<RTCIceCandidate>.Continuation
    let opened: AsyncStream<Void>.Continuation?

    init(candidates: AsyncStream<RTCIceCandidate>.Continuation, opened: AsyncStream<Void>.Continuation?) {
        self.candidates = candidates
        self.opened = opened
    }

    func peerConnection(_ peerConnection: RTCPeerConnection, didGenerate candidate: RTCIceCandidate) {
        candidates.yield(candidate)
    }
    func peerConnection(_ peerConnection: RTCPeerConnection, didChange stateChanged: RTCSignalingState) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didAdd stream: RTCMediaStream) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didRemove stream: RTCMediaStream) {}
    func peerConnectionShouldNegotiate(_ peerConnection: RTCPeerConnection) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didChange newState: RTCIceConnectionState) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didChange newState: RTCIceGatheringState) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didRemove candidates: [RTCIceCandidate]) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didOpen dataChannel: RTCDataChannel) {}
    func dataChannel(_ dataChannel: RTCDataChannel, didReceiveMessageWith buffer: RTCDataBuffer) {}
    func dataChannelDidChangeState(_ dataChannel: RTCDataChannel) {
        if dataChannel.readyState == .open { opened?.yield() }
    }
}
