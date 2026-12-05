@preconcurrency import WebRTC

/// One-time process initialization for libwebrtc (shared by Remote screen and OpenAI Realtime voice calls).
/// Turns on hybrid ML-KEM (`X25519MLKEM768`) over DTLS 1.3; peers that don't support it fall back to classical ECDHE / DTLS 1.2.
enum WebRtcSupport {
    private static let ready: Void = {
        RTCInitFieldTrialDictionary(["WebRTC-EnableDtlsPqc": kRTCFieldTrialEnabledValue])
        RTCInitializeSSL()
    }()

    static func prepare() { _ = ready }
}
