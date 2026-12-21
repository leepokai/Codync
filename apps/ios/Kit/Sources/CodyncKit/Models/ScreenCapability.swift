import Foundation

/// Whether bots can use a computer, or people view its screen, and why not (`capabilities` in the screen state).
public struct ScreenCapability: Codable, Equatable, Sendable {
    /// `unknown`: one of a newer host's, which no row shows.
    public enum Feature: String, Codable, Sendable {
        case computerUse, remoteScreen, unknown

        public init(from decoder: Decoder) throws {
            self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unknown
        }
    }

    /// `unknown`: one of a newer host's, shown as not available.
    public enum Level: String, Codable, Sendable {
        case full, partial, unsupported, unknown

        public init(from decoder: Decoder) throws {
            self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unknown
        }
    }

    public var feature: Feature
    public var level: Level
    /// The host's name for it; one this app doesn't know shows no explanation.
    public var reason: String?
    /// The package or version `reason` is about.
    public var detail: String?

    public init(feature: Feature, level: Level, reason: String? = nil, detail: String? = nil) {
        self.feature = feature
        self.level = level
        self.reason = reason
        self.detail = detail
    }

    /// Someone can fix it in Computer access on that computer.
    var needsSetup: Bool { ["needsSetup", "helperNotRunning", "remoteScreenOff"].contains(reason) }
    /// Nothing done on that computer makes it work as it is.
    var impossible: Bool { level == .unsupported && ["noDisplay", "noPortal", "systemTooOld"].contains(reason) }

    private static let setUp = "Set it up on that computer: Settings → Computer access"

    /// Why it isn't ready, translated; no full stop, as a row's second line.
    func why(platform: String) -> String? {
        switch reason {
        case "asksAfterRestart": L10n.tr("Asks for approval again after each restart")
        case "noAccessibility": L10n.tr("Can't type saved logins: accessibility is off")
        case "remoteScreenOff" where platform == "macos": L10n.tr("Turn on Remote screen on that Mac")
        case "needsSetup", "helperNotRunning", "remoteScreenOff": L10n.tr(Self.setUp)
        case "noDisplay": L10n.tr("This computer has no screen")
        case "noPortal": L10n.tr("This desktop can't share its screen")
        case "notOnWindows": L10n.tr("Not on Windows yet")
        case "gstreamerMissing": L10n.fill(L10n.tr("Missing package: {name}"), ["name": detail ?? "GStreamer"])
        case "systemTooOld": L10n.tr("This system is too old")
        case "driverMissing", "helperMissing": L10n.tr("Reinstall Codync on that computer")
        case "helperOutdated": L10n.tr("Update Codync on that computer")
        default: nil
        }
    }

    static func sentence(_ text: String) -> String { L10n.fill(L10n.tr("{sentence}."), ["sentence": text]) }
}

extension ScreenState {
    public func capability(_ feature: ScreenCapability.Feature) -> ScreenCapability? {
        capabilities.first { $0.feature == feature }
    }

    /// A computer's row for `feature`: how it is, and why when it isn't ready. `nil` from a host that doesn't say.
    public func capabilityRow(_ feature: ScreenCapability.Feature) -> (value: String, why: String?)? {
        guard let capability = capability(feature) else { return nil }
        // Switched off is a choice, not something missing.
        if feature == .remoteScreen, !enabled, capability.level != .unsupported { return ("Off", nil) }
        return switch capability.level {
        case .full: ("Ready", nil)
        case .partial: ("Partial", capability.why(platform: platform))
        case .unsupported, .unknown: ("Not available", capability.why(platform: platform))
        }
    }

    /// What *Use the computer* does on this computer, or what it needs first, translated.
    public var computerUseNote: String {
        let use = "Let this bot see the screen and use the mouse and keyboard."
        guard let capability = capability(.computerUse) else {
            return L10n.tr(controlReady ? use : "Let this bot use apps. On that computer, open Codync → Settings → Computer access to set up permissions first.")
        }
        switch capability.level {
        case .full where !enabled && self.capability(.remoteScreen)?.level != .unsupported:
            return L10n.tr("Let this bot see the screen and use the mouse and keyboard, even with Remote screen off.")
        case .full:
            return L10n.tr(available ? "Let this bot see the screen and use the mouse and keyboard. You can watch and take over from your phone." : use)
        case .partial:
            return [L10n.tr(use), capability.why(platform: platform).map(ScreenCapability.sentence)].compactMap(\.self).joined(separator: " ")
        case .unsupported where capability.reason == "remoteScreenOff" && platform == "macos":
            return L10n.tr("Turn on Remote screen on that Mac first.")
        case .unsupported, .unknown:
            return capability.why(platform: platform).map(ScreenCapability.sentence) ?? L10n.tr("Not available")
        }
    }

    /// *Use the computer* can't be turned on: this computer can't do it at all.
    public var computerUseImpossible: Bool { capability(.computerUse)?.impossible == true }
}
