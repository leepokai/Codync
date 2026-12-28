import Foundation
@preconcurrency import WebRTC

/// One `stats` report for the host: the selected ICE pair and how the video is doing.
enum SessionStats {
    static func sample(_ report: RTCStatisticsReport) -> [String: Any] {
        let all = report.statistics.values
        func first(_ type: String, where match: ([String: NSObject]) -> Bool = { _ in true }) -> [String: NSObject]? {
            all.first { $0.type == type && match($0.values) }?.values
        }
        func video(_ v: [String: NSObject]) -> Bool { (v["kind"] as? String) == "video" }
        var out: [String: Any] = [:]
        let transport = first("transport")
        // `FEFC` (DTLS 1.3) shows the post-quantum key exchange (`WebRTC-EnableDtlsPqc`) took.
        out["tlsVersion"] = transport?["tlsVersion"]
        if let pairId = transport?["selectedCandidatePairId"] as? String,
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
