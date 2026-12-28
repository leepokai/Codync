import CodyncKit
import Foundation
import Observation
import os
@preconcurrency import WebRTC

private let log = Logger(subsystem: "com.pokai.Codync", category: "Screen")

/// One live view of the computer's screen: a WebRTC peer that receives the
/// display as H.264 and sends input over two data channels (`input` reliable,
/// `input-fast` unordered for pointer moves and scrolls). Signaling goes through the host
/// API, with full trickle ICE when the host and helper support it.
@MainActor
@Observable
public final class ScreenSession {
    public enum Phase: Equatable {
        case connecting
        case live
        case reconnecting
        case failed(String)
        case closed
    }

    public private(set) var phase: Phase = .connecting
    public private(set) var track: RTCVideoTrack?
    /// Text the computer copied, waiting for the user to pull it onto the phone.
    public private(set) var remoteClipboard: String?
    public private(set) var lastError: String?
    public private(set) var display: ScreenDisplay?
    /// The display region the video currently shows (points; `nil` = all of it), as confirmed by the computer.
    public private(set) var streamCrop: CGRect?

    private let client: HostClient
    private var session: String?
    private var pc: RTCPeerConnection?
    private var reliable: RTCDataChannel?
    private var fast: RTCDataChannel?
    private var events: PeerEvents?
    private var signaling: ScreenSignaling?
    private var gathered: CheckedContinuation<Void, Never>?
    private var recoverTask: Task<Void, Never>?
    private var gatherTask: Task<Void, Never>?
    private var renewTask: Task<Void, Never>?
    private var connectionTimer: Task<Void, Never>?
    private var generation = 0
    private var recoveryAttempts = 0
    /// The last `view` asked for, sent again whenever an input channel opens: one asked for before it
    /// was open (a viewer that just appeared) or before a reconnect would otherwise be lost.
    @ObservationIgnored private var requestedView: [String: Any]?
    private static let maxRecoveryAttempts = 3

    static let factory: RTCPeerConnectionFactory = {
        WebRtcSupport.prepare()
        return RTCPeerConnectionFactory(encoderFactory: RTCDefaultVideoEncoderFactory(), decoderFactory: RTCDefaultVideoDecoderFactory())
    }()

    public init(client: HostClient, display: ScreenDisplay?) {
        self.client = client
        self.display = display
    }

    // MARK: connection

    public func start() async {
        recoveryAttempts = 0
        phase = .connecting
        do {
            try await connect()
        } catch {
            guard phase == .connecting else { return }
            guard await client.screenFallsBack() else { return fail(error.localizedDescription) }
            // TURN may be what failed: the other way gets a try before this gives up.
            lastError = error.localizedDescription
            phase = .reconnecting
            scheduleRecovery(after: .zero)
        }
    }

    private func connect() async throws {
        let preparing = generation
        let connection = try await client.screenPrepare(failedAttempts: recoveryAttempts)
        guard generation == preparing, phase != .closed, !Task.isCancelled else {
            try? await client.screenClose(session: connection.session)
            throw CancellationError()
        }
        // Reserve the replacement before closing the old viewer so takeover survives renewal.
        let old = session
        teardown()
        let current = generation
        session = connection.session
        if let old { try? await client.screenClose(session: old) }
        try Task.checkCancellation()
        guard generation == current, phase != .closed else { throw CancellationError() }
        let config = RTCConfiguration()
        config.sdpSemantics = .unifiedPlan
        config.iceServers = connection.iceServers.map {
            RTCIceServer(urlStrings: $0.urls, username: $0.username, credential: $0.credential)
        }
        config.tcpCandidatePolicy = .enabled
        config.continualGatheringPolicy = .gatherOnce
        config.bundlePolicy = .maxBundle
        let candidatePair = connection.trickle ? AsyncThrowingStream<ScreenCandidate, Error>.makeStream(bufferingPolicy: .bufferingOldest(ScreenCandidate.maxCount + 1)) : nil
        let events = PeerEvents(owner: self, generation: current, candidates: candidatePair?.continuation)
        guard let pc = Self.factory.peerConnection(with: config, constraints: Self.noConstraints, delegate: events) else {
            throw ScreenError.connectionFailed
        }
        self.events = events
        self.pc = pc
        if let candidatePair {
            let signaling = ScreenSignaling(client: client, session: connection.session, pc: pc, localPair: candidatePair) { [weak self] error in
                guard let self, self.generation == current, self.phase != .closed else { return }
                log.info("screen signaling failed: \(error.localizedDescription)")
                self.lastError = error.localizedDescription
                // Retire this peer now, before fetching a replacement. Its queued callbacks
                // must not restore .live or keep sending input after signaling has failed.
                self.teardown()
                self.phase = .reconnecting
                // An ongoing retry observes the failure when negotiation resumes.
                // Keep its attempt counter instead of replacing it with a new retry loop.
                if self.recoverTask == nil { self.scheduleRecovery(after: .zero) }
            }
            self.signaling = signaling
            try await signaling.subscribe()
            // Subscription failure can retire this peer before the ready waiter resumes.
            try ensureCurrent(pc)
            try signaling.check()
        }

        let initVideo = RTCRtpTransceiverInit()
        initVideo.direction = .recvOnly
        guard let video = pc.addTransceiver(of: .video, init: initVideo) else {
            throw ScreenError.connectionFailed
        }
        // Hardware H.264 first (High, then Constrained Baseline); the rest only as a fallback.
        let codecs = Self.factory.rtpReceiverCapabilities(forKind: kRTCMediaStreamTrackKindVideo).codecs
        let h264 = codecs.filter { $0.name == kRTCVideoCodecH264Name }
            .sorted { ($0.parameters["profile-level-id"] ?? "").hasPrefix("640c") && !($1.parameters["profile-level-id"] ?? "").hasPrefix("640c") }
        try? video.setCodecPreferences(h264 + codecs.filter { $0.name != kRTCVideoCodecH264Name }, error: ())
        track = video.receiver.track as? RTCVideoTrack

        reliable = pc.dataChannel(forLabel: "input", configuration: RTCDataChannelConfiguration())
        let unordered = RTCDataChannelConfiguration()
        unordered.isOrdered = false
        unordered.maxRetransmits = 0
        fast = pc.dataChannel(forLabel: "input-fast", configuration: unordered)
        reliable?.delegate = events

        try await negotiate(pc)
        guard generation == current, phase != .closed else { throw CancellationError() }
        try signaling?.check()
        // Refresh both endpoints before TURN credentials expire, including an idle screen.
        let seconds = max(1, Double(connection.expiresAt) / 1000 - Date().timeIntervalSince1970 - 300)
        renewTask = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(seconds)) } catch { return }
            guard let self, self.generation == current, self.phase != .closed else { return }
            self.phase = .reconnecting
            self.scheduleRecovery(after: .zero)
        }
        connectionTimer = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(30)) } catch { return }
            guard let self, self.generation == current, self.phase != .live else { return }
            self.fail("Couldn't connect to the remote screen. Check the computer's connection and try again.")
        }
    }

    /// Offer → host → answer with the reserved session’s ICE configuration.
    private func negotiate(_ pc: RTCPeerConnection) async throws {
        let signaling = signaling
        let offer = try await pc.offer(for: Self.noConstraints)
        try ensureCurrent(pc)
        try await pc.setLocalDescription(offer)
        try ensureCurrent(pc)
        if signaling == nil { await waitForCandidates(pc) }
        try Task.checkCancellation()
        try ensureCurrent(pc)
        let sdp = signaling == nil ? (pc.localDescription?.sdp ?? offer.sdp) : offer.sdp
        let answer = try await client.screenOffer(sdp: sdp, session: session, display: display?.id)
        try Task.checkCancellation()
        try ensureCurrent(pc)
        session = answer.session
        try await pc.setRemoteDescription(RTCSessionDescription(type: .answer, sdp: answer.sdp))
        try ensureCurrent(pc)
        try await signaling?.installedAnswer()
    }

    /// A newer peer or a close retired `pc` while we waited.
    private func ensureCurrent(_ pc: RTCPeerConnection) throws {
        guard self.pc === pc, phase != .closed else { throw CancellationError() }
    }

    private func waitForCandidates(_ pc: RTCPeerConnection) async {
        guard pc.iceGatheringState != .complete else { return }
        let current = generation
        gatherTask?.cancel()
        gatherTask = Task {
            do { try await Task.sleep(for: .seconds(10)) } catch { return }
            guard self.generation == current else { return }
            self.finishGathering()
        }
        await withCheckedContinuation { gathered = $0 }
    }

    fileprivate func finishGathering(generation: Int? = nil) {
        if let generation, generation != self.generation { return }
        gatherTask?.cancel()
        gatherTask = nil
        gathered?.resume()
        gathered = nil
    }

    fileprivate func iceChanged(_ state: RTCIceConnectionState, generation: Int) {
        guard generation == self.generation, phase != .closed else { return }
        switch state {
        case .connected, .completed:
            signaling?.mediaConnected()
            recoveryAttempts = 0
            connectionTimer?.cancel()
            phase = .live
            lastError = nil
        case .disconnected:
            // Often recovers by itself (Wi-Fi ↔ cellular); reconnect if it does not.
            phase = .reconnecting
            scheduleRecovery(after: .seconds(2))
        case .failed:
            phase = .reconnecting
            scheduleRecovery(after: .zero)
        default:
            break
        }
    }

    private func scheduleRecovery(after delay: Duration) {
        recoverTask?.cancel()
        recoverTask = Task { [weak self] in
            try? await Task.sleep(for: delay)
            while let self, !Task.isCancelled, self.phase == .reconnecting {
                guard self.recoveryAttempts < Self.maxRecoveryAttempts else {
                    self.fail(self.lastError ?? HostError.unreachable.localizedDescription)
                    return
                }
                // A route outage is not a failed WebRTC attempt: wait for the host channel to recover.
                do { try await self.client.transport.waitForRoute() }
                catch {
                    guard !Task.isCancelled, self.phase != .closed else { return }
                    self.fail(error.localizedDescription)
                    return
                }
                guard !Task.isCancelled, self.phase == .reconnecting else { break }
                self.recoveryAttempts += 1
                do {
                    // Re-evaluate the signaling route after Wi-Fi/cellular changes and fetch fresh ICE credentials.
                    try await self.connect()
                    self.recoverTask = nil
                    return
                } catch {
                    guard !Task.isCancelled, self.phase != .closed else { return }
                    log.info("screen reconnect failed: \(error.localizedDescription)")
                    // A failed signaling attempt cancels the rest of it; keep the reason its failure recorded.
                    if !(error is CancellationError) { self.lastError = error.localizedDescription }
                    if self.recoveryAttempts >= Self.maxRecoveryAttempts {
                        self.fail(self.lastError ?? error.localizedDescription)
                        return
                    }
                    try? await Task.sleep(for: .seconds(min(Double(self.recoveryAttempts) * 2, 10)))
                }
            }
            if !Task.isCancelled { self?.recoverTask = nil }
        }
    }

    private func fail(_ message: String) {
        close()
        phase = .failed(message)
    }

    public func close() {
        recoverTask?.cancel()
        recoverTask = nil
        phase = .closed
        if let session {
            let client = client
            Task { try? await client.screenClose(session: session) }
        }
        session = nil
        teardown()
    }

    private func teardown() {
        generation += 1
        signaling?.stop()
        signaling = nil
        renewTask?.cancel()
        connectionTimer?.cancel()
        finishGathering()
        reliable?.close()
        fast?.close()
        pc?.close()
        reliable = nil
        fast = nil
        pc = nil
        events = nil
        track = nil
    }

    // MARK: input

    /// Sends one input event (display points). Pointer moves and scrolls go unordered: a late move is useless and
    /// a lost scroll step costs less than one stuck behind a lost packet. Clicks and keys stay reliable.
    public func send(_ event: [String: Any]) {
        let lossy = ["move", "scroll"].contains(event["type"] as? String)
        let channel = lossy ? (fast?.readyState == .open ? fast : reliable) : reliable
        guard let channel, channel.readyState == .open, let data = try? JSONSerialization.data(withJSONObject: event) else { return }
        channel.sendData(RTCDataBuffer(data: data, isBinary: false))
    }

    /// What to stream: a region of the display (points; `nil` = all of it) at the viewer's pixel size.
    public func view(crop: CGRect?, pixels: CGSize) {
        var msg: [String: Any] = ["type": "view", "long": max(pixels.width, pixels.height), "short": min(pixels.width, pixels.height)]
        if let display { msg["display"] = display.id }
        if let crop { msg["crop"] = [crop.minX, crop.minY, crop.width, crop.height] }
        requestedView = msg
        send(msg)
    }

    public func switchDisplay(_ d: ScreenDisplay) {
        display = d
        requestedView?["display"] = d.id
        requestedView?["crop"] = nil
        send(["type": "view", "display": d.id])
    }

    fileprivate func inputOpened(generation: Int) {
        guard generation == self.generation, phase != .closed, let requestedView else { return }
        send(requestedView)
    }

    public func pushClipboard(_ text: String) {
        send(["type": "clipboard", "text": text])
    }

    public func takeRemoteClipboard() -> String? {
        defer { remoteClipboard = nil }
        return remoteClipboard
    }

    fileprivate func received(_ data: Data, generation: Int) {
        guard generation == self.generation, phase != .closed else { return }
        guard let msg = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { return }
        switch msg["type"] as? String {
        case "clipboard": remoteClipboard = msg["text"] as? String
        case "view":
            if let c = msg["crop"] as? [Double], c.count == 4 {
                streamCrop = CGRect(x: c[0], y: c[1], width: c[2], height: c[3])
            } else {
                streamCrop = nil
            }
        case "error": lastError = msg["message"] as? String
        default: break
        }
    }

    private static let noConstraints = RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil)
}

/// WebRTC delegate callbacks arrive on its signaling thread; this hops them to the main actor.
private final class PeerEvents: NSObject, RTCPeerConnectionDelegate, RTCDataChannelDelegate, Sendable {
    private let owner: WeakBox
    private let generation: Int
    let candidates: AsyncThrowingStream<ScreenCandidate, Error>.Continuation?

    @MainActor init(owner: ScreenSession, generation: Int, candidates: AsyncThrowingStream<ScreenCandidate, Error>.Continuation? = nil) {
        self.owner = WeakBox(owner)
        self.generation = generation
        self.candidates = candidates
    }

    func peerConnection(_ peerConnection: RTCPeerConnection, didChange stateChanged: RTCSignalingState) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didAdd stream: RTCMediaStream) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didRemove stream: RTCMediaStream) {}
    func peerConnectionShouldNegotiate(_ peerConnection: RTCPeerConnection) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didGenerate candidate: RTCIceCandidate) {
        emit(ScreenCandidate(candidate: candidate.sdp, sdpMLineIndex: candidate.sdpMLineIndex, sdpMid: candidate.sdpMid))
    }

    private func emit(_ event: ScreenCandidate) {
        guard let candidates else { return }
        if case .dropped = candidates.yield(event) {
            candidates.finish(throwing: ScreenError.candidateOverflow)
        }
    }
    func peerConnection(_ peerConnection: RTCPeerConnection, didRemove candidates: [RTCIceCandidate]) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didOpen dataChannel: RTCDataChannel) {}
    func dataChannelDidChangeState(_ dataChannel: RTCDataChannel) {
        guard dataChannel.readyState == .open else { return }
        let owner = owner
        let generation = generation
        Task { @MainActor in owner.value?.inputOpened(generation: generation) }
    }

    func peerConnection(_ peerConnection: RTCPeerConnection, didChange newState: RTCIceConnectionState) {
        let owner = owner
        let generation = generation
        Task { @MainActor in owner.value?.iceChanged(newState, generation: generation) }
    }

    func peerConnection(_ peerConnection: RTCPeerConnection, didChange newState: RTCIceGatheringState) {
        guard newState == .complete else { return }
        emit(.complete)
        let owner = owner
        let generation = generation
        Task { @MainActor in owner.value?.finishGathering(generation: generation) }
    }

    func dataChannel(_ dataChannel: RTCDataChannel, didReceiveMessageWith buffer: RTCDataBuffer) {
        let data = buffer.data
        let owner = owner
        let generation = generation
        Task { @MainActor in owner.value?.received(data, generation: generation) }
    }
}

private final class WeakBox: Sendable {
    @MainActor weak var value: ScreenSession?
    @MainActor init(_ value: ScreenSession) { self.value = value }
}
