import Foundation
@preconcurrency import WebRTC

/// The encoding the host picks for a session's path and bandwidth (`answer` and `tune`, see `host/src/screen/quality.rs`).
struct Encoding {
    var maxBitrate: Int
    var maxFramerate: Int
    /// Longest side of the frames sent, in pixels; `nil` = whatever the viewer can show.
    var maxLongEdge: Double?

    init(_ p: [String: Any]) {
        maxBitrate = min(16_000_000, max(100_000, p["maxBitrateBps"] as? Int ?? 16_000_000))
        maxFramerate = min(60, max(1, p["maxFramerate"] as? Int ?? 60))
        maxLongEdge = (p["maxLongEdge"] as? Double).flatMap { $0 >= 320 ? $0 : nil }
    }
}

/// One `stats` report for the host: the selected ICE pair and how the video is doing.
enum SessionStats {
    static func sample(_ report: RTCStatisticsReport) -> [String: Any] {
        let all = report.statistics.values
        func first(_ type: String, where match: ([String: NSObject]) -> Bool = { _ in true }) -> [String: NSObject]? {
            all.first { $0.type == type && match($0.values) }?.values
        }
        func video(_ v: [String: NSObject]) -> Bool { (v["kind"] as? String) == "video" }
        var out: [String: Any] = [:]
        if let pairId = first("transport")?["selectedCandidatePairId"] as? String,
           let pair = report.statistics[pairId]?.values {
            out["rttMs"] = (pair["currentRoundTripTime"] as? NSNumber).map { $0.doubleValue * 1000 }
            out["availableBitrate"] = pair["availableOutgoingBitrate"]
            if let id = pair["localCandidateId"] as? String, let local = report.statistics[id]?.values {
                out["localType"] = local["candidateType"]
                out["localAddress"] = local["address"] ?? local["ip"]
                out["localProtocol"] = local["relayProtocol"] ?? local["protocol"]
            }
            if let id = pair["remoteCandidateId"] as? String, let remote = report.statistics[id]?.values {
                out["remoteType"] = remote["candidateType"]
                out["remoteAddress"] = remote["address"] ?? remote["ip"]
            }
        }
        if let rtp = first("outbound-rtp", where: video) {
            out["fps"] = rtp["framesPerSecond"]
            out["width"] = rtp["frameWidth"]
            out["height"] = rtp["frameHeight"]
            out["qualityLimitation"] = rtp["qualityLimitationReason"]
            out["pli"] = rtp["pliCount"]
            out["keyframes"] = rtp["keyFramesEncoded"]
            out["packetsSent"] = rtp["packetsSent"]
        }
        if let rr = first("remote-inbound-rtp", where: video) {
            out["packetsLost"] = rr["packetsLost"]
            out["fractionLost"] = rr["fractionLost"]
        }
        return out
    }
}
