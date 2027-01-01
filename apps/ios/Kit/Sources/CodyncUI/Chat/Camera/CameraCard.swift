import AVFoundation
import CodyncKit
import SwiftUI
import UIKit

/// + → Camera: the live camera in a large card in the message box's place, the chat still above it. The shutter
/// takes a photo, which joins the box's files as a Photos pick does, and the card closes; Back closes it with none.
/// "…" switches between the back and front camera and sets the flash. With camera access off, the card says so and
/// opens Settings.
struct CameraCard: View {
    /// Adds the photo to the box's files; false when the box takes no files now.
    let attach: (OutgoingFile) -> Bool
    let close: () -> Void
    @State private var camera = CameraCapture()
    /// The last shot that gave no photo, said on the card until the next one.
    @State private var failure: CameraFailure?
    @State private var attached = false
    /// The shot on its way, from the shutter to the box's files: one at a time, dropped when the card closes.
    @State private var shot: Task<Void, Never>?
    @Environment(\.openURL) private var openURL

    private let controlSize: CGFloat = 44
    private let shutterSize: CGFloat = 68

    var body: some View {
        ZStack(alignment: .bottom) {
            content
            controls
        }
        .aspectRatio(3 / 4, contentMode: .fit)
        .frame(maxWidth: .infinity)
        .clipShape(RoundedRectangle(cornerRadius: Radius.xl, style: .continuous))
        .task {
            Analytics.shared.capture(.composerCameraOpened)
            await camera.start()
        }
        .onDisappear {
            shot?.cancel()
            camera.stop()
            let outcome: CameraOutcome = attached ? .attached : failure.map(CameraOutcome.failed) ?? .closed(at: camera.phase)
            Analytics.shared.capture(.composerCameraClosed(outcome, lens: camera.lens))
            // Another page or tab covers it: its camera doesn't start again.
            close()
        }
        .animation(Motion.fade, value: camera.phase)
        .animation(Motion.fade, value: failure)
    }

    @ViewBuilder private var content: some View {
        switch camera.phase {
        case .starting, .live, .capturing:
            ZStack {
                Palette.black
                if let sample = camera.sample {
                    Image(uiImage: sample).resizable().scaledToFill()
                } else {
                    CameraPreview(camera: camera)
                }
                if let failure {
                    Text(L10n.tr(failure == .tooLarge ? "The photo is larger than 100 MB." : "Couldn't take the photo."))
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(Palette.white)
                        .padding(.horizontal, Space.s12)
                        .padding(.vertical, Space.s6)
                        .background(Palette.shade, in: Capsule())
                        .frame(maxHeight: .infinity, alignment: .top)
                        .padding(.top, Space.s14)
                        .transition(.opacity)
                }
            }
        case .denied:
            notice(icon: "camera", title: "Camera access is off",
                   message: "Allow camera access in Settings to take a photo here.", settings: true)
        case .unavailable:
            notice(icon: "camera", title: "No camera", message: "This device has no camera to take a photo with.")
        case .failed:
            notice(icon: "exclamationmark.triangle", title: "Couldn't start the camera",
                   message: "Close the camera and try again.")
        }
    }

    private func notice(icon: String, title: String, message: String, settings: Bool = false) -> some View {
        VStack(spacing: Space.s10) {
            Image(systemName: icon)
                .font(.system(size: 30, weight: .light))
                .foregroundStyle(Palette.secondary)
            Text(L10n.tr(title)).font(.headline).foregroundStyle(Palette.text)
            Text(L10n.tr(message))
                .font(.footnote)
                .foregroundStyle(Palette.secondary)
                .multilineTextAlignment(.center)
            if settings {
                Button(L10n.tr("Camera settings")) {
                    if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
                }
                .buttonStyle(.secondary)
                .padding(.top, Space.s6)
            }
        }
        .padding(.horizontal, Space.s24)
        .padding(.bottom, controlSize)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Palette.surface)
    }

    /// Back, the shutter and "…" along the bottom, over the picture.
    private var controls: some View {
        HStack {
            Button(action: close) { controlLabel("chevron.left") }
            .buttonStyle(PressScale())
            .accessibilityLabel(L10n.tr("Close camera"))
            Spacer()
            if camera.phase.showsCamera {
                shutter
                Spacer()
                options
            }
        }
        .padding(Space.s16)
    }

    /// A white disc in a glass ring; held off until the camera runs and while a shot is on its way.
    private var shutter: some View {
        Button(action: shoot) {
            Circle()
                .fill(Palette.white)
                .padding(Space.s6)
                .frame(width: shutterSize, height: shutterSize)
                .glass(in: Circle(), as: .label)
                .contentShape(Circle())
        }
        .buttonStyle(PressScale())
        .disabled(!canShoot)
        .opacity(canShoot ? 1 : 0.5)
        .accessibilityLabel(L10n.tr("Take photo"))
    }

    /// The camera's settings, from the system menu: the other lens, and the flash where the lens has one.
    @ViewBuilder private var options: some View {
        let items = optionItems
        if items.isEmpty {
            Color.clear.frame(width: controlSize, height: controlSize)
        } else {
            DropdownMenu { items } label: { controlLabel("ellipsis") }
                .accessibilityLabel(L10n.tr("Camera options"))
        }
    }

    /// Back's and "…"'s look: a symbol in a glass circle over the picture.
    private func controlLabel(_ symbol: String) -> some View {
        Image(systemName: symbol)
            .font(.system(size: 17, weight: .semibold))
            .foregroundStyle(Palette.text)
            .frame(width: controlSize, height: controlSize)
            .glass(in: Circle(), as: .label)
            .contentShape(Circle())
    }

    private var optionItems: [MenuItem] {
        var items: [MenuItem] = []
        if camera.canSwitch {
            items.append(MenuItem(camera.lens == .back ? "Front camera" : "Back camera",
                                  icon: "arrow.triangle.2.circlepath.camera") { camera.switchLens() })
        }
        if camera.hasFlash {
            var flash = MenuItem("Flash", icon: camera.flash.icon) {}
            flash.submenu = CameraFlash.allCases.map { mode in
                MenuItem(mode.title, icon: mode.icon, selected: camera.flash == mode) { camera.flash = mode }
            }
            items.append(flash)
        }
        return items
    }

    private var canShoot: Bool { camera.phase.canShoot && shot == nil }

    private func shoot() {
        guard canShoot else { return }
        shot = Task {
            defer { shot = nil }
            do throws(CameraFailure) {
                let picture = try await camera.takePhoto()
                // Made upright and JPEG off the main thread: a full-size photo takes a moment.
                let made = await Task.detached(operation: { OutgoingFile.cameraPhoto(picture) }).value
                // Back closed the card meanwhile: the photo is dropped, not added behind the user's back.
                guard !Task.isCancelled else { return }
                switch made {
                case .success(let file):
                    // Not attached only when the box stopped taking files meanwhile: nothing to say on the card.
                    attached = attach(file)
                    close()
                case .failure(let reason):
                    failure = reason
                }
            } catch {
                failure = error
            }
        }
    }
}

/// The capture session's live picture.
private struct CameraPreview: UIViewRepresentable {
    let camera: CameraCapture

    func makeUIView(context: Context) -> PreviewView {
        let view = PreviewView()
        camera.attach(view.preview)
        return view
    }

    func updateUIView(_ view: PreviewView, context: Context) {}

    final class PreviewView: UIView {
        let preview = AVCaptureVideoPreviewLayer()

        override init(frame: CGRect) {
            super.init(frame: frame)
            layer.addSublayer(preview)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { nil }

        override func layoutSubviews() {
            super.layoutSubviews()
            preview.frame = bounds
        }
    }
}
