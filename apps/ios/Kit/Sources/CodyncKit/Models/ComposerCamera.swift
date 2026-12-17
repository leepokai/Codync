import Foundation

/// The composer's camera card (+ → Camera): what it shows, and how a visit to it ended. The capture itself is
/// AVFoundation's (`CameraCapture`, CodyncUI); this is the part that holds no camera, so it can be tested.
public enum CameraLens: String, Sendable {
    case back, front

    public var flipped: CameraLens { self == .back ? .front : .back }
}

public enum CameraFlash: String, CaseIterable, Sendable {
    case auto, on, off

    public var title: String {
        switch self {
        case .auto: "Auto"
        case .on: "On"
        case .off: "Off"
        }
    }

    public var icon: String {
        switch self {
        case .auto: "bolt.badge.automatic"
        case .on: "bolt"
        case .off: "bolt.slash"
        }
    }
}

/// Camera permission as the system reports it (AVFoundation's `AVAuthorizationStatus`).
public enum CameraAccess: Sendable {
    case allowed, notAsked, denied, restricted
}

/// Why the camera card couldn't give a photo: the camera wouldn't start, the shot failed, the shot couldn't become a
/// JPEG, or the JPEG is past the attachment limit.
public enum CameraFailure: String, Error, Equatable, Sendable {
    case start, capture, encode, tooLarge = "too_large"
}

/// What the card shows.
public enum CameraPhase: Equatable, Sendable {
    /// Waiting for the permission prompt's answer, or for the camera to start.
    case starting
    case live
    /// A shot on its way: the shutter is held off.
    case capturing
    /// Camera access is off for Codync (or restricted): the card says so and offers the Settings app.
    case denied
    /// This device has no camera (the Simulator, some iPads).
    case unavailable
    case failed(CameraFailure)

    /// Where the card starts: no camera, or access refused, before anything is started.
    public static func opening(access: CameraAccess, hasCamera: Bool) -> CameraPhase {
        guard hasCamera else { return .unavailable }
        switch access {
        case .allowed, .notAsked: return .starting
        case .denied, .restricted: return .denied
        }
    }

    public var canShoot: Bool { self == .live }
    /// The camera's picture is on the card, with the shutter and "…" under it.
    public var showsCamera: Bool { self == .starting || self == .live || self == .capturing }
}

/// How a visit to the camera card ended (`composer_camera_closed`).
public enum CameraOutcome: Equatable, Sendable {
    case attached, cancelled, denied, unavailable, failed(CameraFailure)

    /// The card closed without a photo, from what it showed.
    public static func closed(at phase: CameraPhase) -> CameraOutcome {
        switch phase {
        case .denied: .denied
        case .unavailable: .unavailable
        case .failed(let failure): .failed(failure)
        case .starting, .live, .capturing: .cancelled
        }
    }

    public var name: String {
        switch self {
        case .attached: "attached"
        case .cancelled: "cancelled"
        case .denied: "denied"
        case .unavailable: "unavailable"
        case .failed: "failed"
        }
    }

    public var failure: CameraFailure? {
        if case .failed(let failure) = self { failure } else { nil }
    }
}

public extension OutgoingFile {
    /// A photo the camera card took, as the composer attaches it: JPEG (an agent may not read HEIC), upright and at
    /// most `ImageData.largestPixels` on its long side, as Photos sends; `encode` when the shot can't be read as a picture.
    static func cameraPhoto(_ shot: Data, at date: Date = .now) -> Result<OutgoingFile, CameraFailure> {
        guard let jpeg = ImageData.jpeg(shot) else { return .failure(.encode) }
        guard jpeg.count <= maxSize else { return .failure(.tooLarge) }
        return .success(OutgoingFile(name: "camera-\(Int(date.timeIntervalSince1970)).jpg", data: jpeg))
    }
}
