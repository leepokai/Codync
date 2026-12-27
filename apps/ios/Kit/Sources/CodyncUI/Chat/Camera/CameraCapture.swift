@preconcurrency import AVFoundation
import CodyncKit
import SwiftUI
import UIKit

/// The composer camera card's capture session (AVFoundation): asks for access, runs the preview, switches lens and
/// flash, and takes one photo at a time. The card owns it, so it exists only while the card is open. The session
/// changes on a queue of its own, as AVFoundation asks (starting it blocks); what the card shows (`phase`) changes on
/// the main actor.
@MainActor @Observable final class CameraCapture {
    private(set) var phase: CameraPhase
    private(set) var lens: CameraLens = .back
    var flash: CameraFlash = .auto
    /// The lens in use has a flash (front cameras mostly don't).
    private(set) var hasFlash = false
    /// The other lens exists.
    private(set) var canSwitch = false
    /// A stand-in picture for the camera (`CameraStandIn.photo`): the Simulator has none.
    let sample: UIImage?

    @ObservationIgnored let session = AVCaptureSession()
    @ObservationIgnored private let output = AVCapturePhotoOutput()
    @ObservationIgnored private let queue = DispatchQueue(label: "app.codync.camera")
    @ObservationIgnored private var input: AVCaptureDeviceInput?
    @ObservationIgnored private var rotation: AVCaptureDevice.RotationCoordinator?
    @ObservationIgnored private var previewAngle: NSKeyValueObservation?
    @ObservationIgnored private weak var preview: AVCaptureVideoPreviewLayer?
    /// The shot on its way.
    @ObservationIgnored private var shot: PhotoDelegate?
    /// The card closed: nothing may start the camera after this.
    @ObservationIgnored private var stopped = false

    init() {
        switch CameraStandIn.current {
        case .photo:
            sample = CameraStandIn.picture()
            phase = .live
        case .denied:
            sample = nil
            phase = .denied
        case .unavailable:
            sample = nil
            phase = .unavailable
        case nil:
            sample = nil
            phase = .opening(access: Self.access, hasCamera: (Self.device(.back) ?? Self.device(.front)) != nil)
        }
    }

    private static var access: CameraAccess {
        switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .authorized: .allowed
        case .notDetermined: .notAsked
        case .restricted: .restricted
        default: .denied
        }
    }

    private static func device(_ lens: CameraLens) -> AVCaptureDevice? {
        AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: lens == .back ? .back : .front)
    }

    /// Asks for access the first time, then starts the back camera (the front one where there's no back one).
    func start() async {
        guard phase == .starting, !stopped else { return }
        if Self.access == .notAsked, !(await AVCaptureDevice.requestAccess(for: .video)) {
            if !stopped { phase = .denied }
            return
        }
        canSwitch = Self.device(.back) != nil && Self.device(.front) != nil
        await use(Self.device(.back) != nil ? .back : .front)
        guard phase == .starting, !stopped else { return }
        let session = session
        let running = await run {
            session.startRunning()
            return session.isRunning
        }
        // Closed while it started: the queue runs this stop after that start, so the camera never stays on.
        guard !stopped else { return stop() }
        phase = running ? .live : .failed(.start)
    }

    func stop() {
        stopped = true
        previewAngle = nil
        let session = session
        queue.async { session.stopRunning() }
    }

    func switchLens() {
        guard canSwitch, phase == .live else { return }
        Task { await use(lens.flipped) }
    }

    /// The preview layer the card draws: it is upright and mirrored for the front camera, as a mirror is.
    func attach(_ layer: AVCaptureVideoPreviewLayer) {
        preview = layer
        layer.session = session
        layer.videoGravity = .resizeAspectFill
        followRotation()
    }

    /// Takes the photo as the camera sees it, upright for how the phone is held, and never mirrored (text in it reads
    /// the right way, as the Camera app saves it). Throws `capture` when the shot fails.
    func takePhoto() async throws(CameraFailure) -> Data {
        guard phase.canShoot else { throw .capture }
        if let sample {
            guard let data = sample.jpegData(compressionQuality: 0.9) else { throw .encode }
            return data
        }
        phase = .capturing
        defer { if phase == .capturing { phase = .live } }
        let settings = AVCapturePhotoSettings()
        if hasFlash, output.supportedFlashModes.contains(flash.mode) { settings.flashMode = flash.mode }
        if let connection = output.connection(with: .video) {
            if let angle = rotation?.videoRotationAngleForHorizonLevelCapture, connection.isVideoRotationAngleSupported(angle) {
                connection.videoRotationAngle = angle
            }
            if connection.isVideoMirroringSupported {
                connection.automaticallyAdjustsVideoMirroring = false
                connection.isVideoMirrored = false
            }
        }
        let output = output
        let data: Data? = await withCheckedContinuation { done in
            // Held here until it answers (the output's own hold on it isn't documented); it answers exactly once.
            let delegate = PhotoDelegate { done.resume(returning: $0) }
            shot = delegate
            output.capturePhoto(with: settings, delegate: delegate)
        }
        shot = nil
        guard let data else { throw .capture }
        return data
    }

    private func use(_ next: CameraLens) async {
        guard let device = Self.device(next), let newInput = try? AVCaptureDeviceInput(device: device) else {
            phase = .failed(.start)
            return
        }
        let (session, output, old) = (session, output, input)
        let added = await run {
            session.beginConfiguration()
            defer { session.commitConfiguration() }
            if session.canSetSessionPreset(.photo) { session.sessionPreset = .photo }
            if let old { session.removeInput(old) }
            guard session.canAddInput(newInput) else {
                if let old { session.addInput(old) }
                return false
            }
            session.addInput(newInput)
            if session.outputs.isEmpty, session.canAddOutput(output) { session.addOutput(output) }
            return true
        }
        guard added else {
            phase = .failed(.start)
            return
        }
        input = newInput
        lens = next
        hasFlash = device.hasFlash
        followRotation()
    }

    /// Keeps the preview upright, and the next photo level with the horizon, as the phone turns.
    private func followRotation() {
        guard let device = input?.device else { return }
        let coordinator = AVCaptureDevice.RotationCoordinator(device: device, previewLayer: preview)
        rotation = coordinator
        previewAngle = coordinator.observe(\.videoRotationAngleForHorizonLevelPreview, options: [.initial, .new]) { [weak self] coordinator, _ in
            let angle = coordinator.videoRotationAngleForHorizonLevelPreview
            Task { @MainActor in self?.rotatePreview(to: angle) }
        }
    }

    private func rotatePreview(to angle: CGFloat) {
        guard let connection = preview?.connection, connection.isVideoRotationAngleSupported(angle) else { return }
        connection.videoRotationAngle = angle
    }

    private func run<T: Sendable>(_ work: @escaping @Sendable () -> T) async -> T {
        await withCheckedContinuation { done in queue.async { done.resume(returning: work()) } }
    }
}

/// What UI tests put in the camera's place (`-cameraStandIn photo|denied|unavailable` at launch, Debug builds only):
/// the Simulator has no camera and no way to turn camera access off.
enum CameraStandIn: String {
    case photo, denied, unavailable

    static var current: CameraStandIn? {
        #if DEBUG
        UserDefaults.standard.string(forKey: "cameraStandIn").flatMap(CameraStandIn.init(rawValue:))
        #else
        nil
        #endif
    }

    static func picture() -> UIImage {
        let size = CGSize(width: 600, height: 800)
        return UIGraphicsImageRenderer(size: size).image { context in
            // design-value-ok: what the stand-in camera sees, in no design
            UIColor.systemTeal.setFill()
            context.fill(CGRect(origin: .zero, size: size))
            // design-value-ok: what the stand-in camera sees, in no design
            UIColor.systemOrange.setFill()
            context.cgContext.fillEllipse(in: CGRect(x: 150, y: 250, width: 300, height: 300))
        }
    }
}

private extension CameraFlash {
    var mode: AVCaptureDevice.FlashMode {
        switch self {
        case .auto: .auto
        case .on: .on
        case .off: .off
        }
    }
}

/// One photo's callbacks: its file data once processed, or nil when the shot failed or was dropped. The capture's
/// last callback (`didFinishCaptureFor`) always comes, so the answer is given there at the latest, and only once.
private final class PhotoDelegate: NSObject, AVCapturePhotoCaptureDelegate {
    private var done: ((Data?) -> Void)?

    init(done: @escaping (Data?) -> Void) {
        self.done = done
    }

    private func answer(_ data: Data?) {
        done?(data)
        done = nil
    }

    func photoOutput(_ output: AVCapturePhotoOutput, didFinishProcessingPhoto photo: AVCapturePhoto, error: Error?) {
        answer(error == nil ? photo.fileDataRepresentation() : nil)
    }

    func photoOutput(_ output: AVCapturePhotoOutput, didFinishCaptureFor resolvedSettings: AVCaptureResolvedPhotoSettings,
                     error: Error?) {
        answer(nil)
    }
}
