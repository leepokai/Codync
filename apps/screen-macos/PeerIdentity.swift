import Foundation
import Security

/// Why Codync Screen hung up on whatever listened on `screen.sock` (`refused` to the host, `screen_peer_refused`).
enum PeerRefusal: String, CaseIterable, Sendable {
    /// The kernel couldn't say who it is, or this build has no team to compare with.
    case unidentified
    /// Not codync-host signed by Codync's team.
    case wrongSignature = "wrong_signature"
}

/// Who is on the other end of `screen.sock`. Whoever answers there could ask us to act with our
/// Screen Recording and Accessibility grants, so we talk only to codync-host signed by our own team
/// (`host/src/screen/peer.rs` checks us the same way). The peer is named by its audit token, so a
/// process that takes over a pid can't pass for the host.
enum PeerIdentity {
    /// Our team (`CodyncTeamID` in Info.plist, the build's `DEVELOPMENT_TEAM`).
    static var team: String? {
        guard let team = Bundle.main.object(forInfoDictionaryKey: "CodyncTeamID") as? String,
              !team.isEmpty, !team.hasPrefix("$(")
        else { return nil }
        return team
    }

    static func hostRequirement(team: String) -> String {
        #"anchor apple generic and certificate leaf[subject.OU] = "\#(team)" and identifier "codync-host""#
    }

    /// Whether the peer of `fd` is codync-host from our team: nil when it is.
    static func checkHost(_ fd: Int32) -> PeerRefusal? {
        guard let team else { return .unidentified }
        return check(fd, meets: hostRequirement(team: team))
    }

    /// Whether the process on the other end of `fd` meets the code `requirement`: nil when it does.
    static func check(_ fd: Int32, meets requirement: String) -> PeerRefusal? {
        var token = audit_token_t()
        var length = socklen_t(MemoryLayout<audit_token_t>.size)
        guard getsockopt(fd, SOL_LOCAL, LOCAL_PEERTOKEN, &token, &length) == 0,
              Int(length) == MemoryLayout<audit_token_t>.size
        else { return .unidentified }
        let data = withUnsafeBytes(of: &token) { Data($0) }
        var code: SecCode?
        let attributes = [kSecGuestAttributeAudit: data] as CFDictionary
        guard SecCodeCopyGuestWithAttributes(nil, attributes, [], &code) == errSecSuccess, let code else {
            return .unidentified
        }
        var parsed: SecRequirement?
        guard SecRequirementCreateWithString(requirement as CFString, [], &parsed) == errSecSuccess, let parsed else {
            return .wrongSignature
        }
        return SecCodeCheckValidity(code, [], parsed) == errSecSuccess ? nil : .wrongSignature
    }
}
