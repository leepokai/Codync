import CodyncKit
import SwiftUI
import UniformTypeIdentifiers

/// A local attachment, shown before it is uploaded or sent.
struct ComposerAttachment: View {
    let file: OutgoingFile
    let remove: () -> Void
    @State private var image: CGImage?
    @State private var loaded = false
    @Environment(\.displayScale) private var displayScale

    private var size: CGFloat { 112 }
    private var expectsImage: Bool {
        UTType(filenameExtension: (file.name as NSString).pathExtension)?.conforms(to: .image) == true
    }

    var body: some View {
        Group {
            if image != nil || (expectsImage && !loaded) {
                ZStack {
                    RoundedRectangle(cornerRadius: Radius.l).fill(Palette.surface)
                    if let image {
                        Image(decorative: image, scale: displayScale)
                            .resizable()
                            .scaledToFit()
                    } else {
                        Image(systemName: "photo").foregroundStyle(Palette.secondary)
                    }
                }
                .frame(width: size, height: size)
                .clipShape(RoundedRectangle(cornerRadius: Radius.l))
                .accessibilityLabel(L10n.fill(L10n.tr("Image attachment: {name}"), ["name": file.name]))
                .overlay(alignment: .topTrailing) {
                    removeButton
                        .foregroundStyle(Palette.white)
                        .background(Palette.shade, in: Circle())
                        .padding(Space.s4)
                }
            } else {
                HStack(spacing: Space.s6) {
                    Image(systemName: AttachmentIcon.symbol(file.name))
                        .foregroundStyle(Palette.secondary)
                    Text(file.name)
                        .font(.footnote)
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .frame(maxWidth: 160, alignment: .leading)
                    removeButton.foregroundStyle(Palette.secondary)
                }
                .padding(.leading, Space.s10)
                .padding(.trailing, Space.s4)
                .padding(.vertical, Space.s4)
                .background(Palette.surface, in: Capsule())
            }
        }
        .task(id: file.id) {
            let data = file.data
            let pixels = Int(size * displayScale)
            let thumbnail = await Task.detached(priority: .userInitiated) {
                ImageData.thumbnail(data, maxPixels: pixels)
            }.value
            guard !Task.isCancelled else { return }
            image = thumbnail
            loaded = true
        }
    }

    private var removeButton: some View {
        Button(action: remove) {
            Image(systemName: "xmark")
                .font(.system(size: 11, weight: .bold))
                .frame(width: 28, height: 28)
                .contentShape(Circle())
        }
        .buttonStyle(PressScale())
        .accessibilityLabel(L10n.fill(L10n.tr("Remove {name}"), ["name": file.name]))
        .help(L10n.tr("Remove"))
    }
}
