import CodyncKit
import ImageIO
import SwiftUI
import UniformTypeIdentifiers

/// Files in messages: preparing picked, pasted and dropped files, and showing sent ones.

/// Anything dropped or pasted: a file, or bare image data.
struct PickedFile: Transferable {
    let file: OutgoingFile

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .item) { received in
            PickedFile(file: .prepared(name: received.file.lastPathComponent, data: try Data(contentsOf: received.file)))
        }
        DataRepresentation(importedContentType: .image) { data in
            PickedFile(file: .prepared(name: OutgoingFile.unnamed(ImageData.isPNG(data) ? "png" : "jpg"), data: data))
        }
    }

    /// Loads what item providers (pasteboard, drops) carry.
    @MainActor static func load(_ providers: [NSItemProvider]) async -> [OutgoingFile] {
        var files: [OutgoingFile] = []
        for provider in providers {
            let file: OutgoingFile? = await withCheckedContinuation { done in
                _ = provider.loadTransferable(type: PickedFile.self) { done.resume(returning: try? $0.get().file) }
            }
            if let file { files.append(file) }
        }
        return files
    }
}

/// Where a picture's bytes are on the computer: a file sent with a message, or one a bot shared.
enum ImageSource: Hashable {
    case sent(Attachment, botId: String)
    case shared(SharedFile, entryId: String, botId: String)

    var id: String {
        switch self {
        case .sent(let file, _): file.id
        case .shared(let file, _, _): file.id
        }
    }

    var name: String {
        switch self {
        case .sent(let file, _): file.name
        case .shared(let file, _, _): file.name
        }
    }

    /// Its size as its message says it.
    var pixels: CGSize? {
        let (width, height) = switch self {
        case .sent(let file, _): (file.width, file.height)
        case .shared(let file, _, _): (file.width, file.height)
        }
        guard let width, let height, width > 0, height > 0 else { return nil }
        return CGSize(width: width, height: height)
    }

    /// The chat it's in.
    var botId: String {
        switch self {
        case .sent(_, let botId), .shared(_, _, let botId): botId
        }
    }

    /// The whole file, fetched once and then read from the cache.
    @MainActor func data(_ model: BotStore) async -> Data? {
        switch self {
        case .sent(let file, let botId): await model.attachmentData(file, bot: botId)
        case .shared(let file, let entryId, _): await model.sharedFileData(file, entryId: entryId)
        }
    }
}

/// Files sent with a message, on the sender's side: images as pictures (tap for full size; long-press for the
/// message's menu, with Copy image and Copy name for Copy), other files as cards (long-press for the message's menu,
/// with Copy name for Copy: a message with only files has no bubble to carry a failed one's Delete).
struct AttachmentList: View {
    let attachments: [Attachment]
    let botId: String
    let menu: MessageMenu
    @Environment(BotStore.self) private var model
    @Environment(\.openImage) private var openImage

    var body: some View {
        VStack(alignment: .trailing, spacing: Space.s4) {
            ForEach(attachments) { file in
                if file.isImage {
                    let source = ImageSource.sent(file, botId: botId)
                    AttachmentImage(source, maxPixels: ChatPictures.rowPixels)
                        .frame(maxWidth: 220, maxHeight: 280)
                        .clipShape(RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
                        .contentShape(Rectangle())
                        .onTapGesture { openImage(ImageViewing(source: source, menu: menu)) }
                        .contextActions(reactions: menu.reactions) { menu.items(copy: ImageCopy.menuItems(source, model: model)) }
                        .accessibilityLabel(file.name)
                        .accessibilityAddTraits(.isButton)
                } else {
                    card(file)
                }
            }
        }
    }

    private func card(_ file: Attachment) -> some View {
        HStack(spacing: Space.s8) {
            Image(systemName: AttachmentIcon.symbol(file.name))
                .font(.system(size: 16))
                .foregroundStyle(Palette.secondary)
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(file.name)
                    .font(.subheadline)
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Text(ByteCountFormatter.string(fromByteCount: file.size, countStyle: .file))
                    .font(.caption2)
                    .foregroundStyle(Palette.tertiary)
            }
        }
        .padding(.horizontal, Space.s12)
        .padding(.vertical, Space.s8)
        .background(Palette.bubbleUser, in: RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
        .contextActions(reactions: menu.reactions) {
            menu.items(copy: [MenuItem("Copy name", icon: "square.on.square") { Pasteboard.copy(file.name) }])
        }
        .accessibilityElement(children: .combine)
    }
}

/// A picture from the computer (a sent image or one a bot shared), fetched once and then read from the cache. Until it is
/// here its place has its shape (`ChatPictures.size`), so a chat's rows don't move as pictures arrive.
struct AttachmentImage: View {
    let source: ImageSource
    let maxPixels: Int
    var contentMode: ContentMode = .fit
    @Environment(BotStore.self) private var model
    @State private var image: CGImage?

    init(_ source: ImageSource, maxPixels: Int, contentMode: ContentMode = .fit) {
        self.source = source
        self.maxPixels = maxPixels
        self.contentMode = contentMode
    }

    private var inRow: Bool { maxPixels == ChatPictures.rowPixels }

    /// A row's picture as it was drawn lately.
    private var drawn: CGImage? { inRow ? ChatPictures.shared.image(of: source) : nil }

    var body: some View {
        let place = ChatPictures.shared.size(of: source)
        Group {
            if let image = image ?? drawn {
                let size = CGSize(width: image.width, height: image.height)
                // The place's own shape where it is right: a thumbnail's is a pixel off.
                Image(decorative: image, scale: 1).resizable()
                    .aspectRatio(place.flatMap { size.hasShape(of: $0) ? $0 : nil } ?? size, contentMode: contentMode)
            } else if let place {
                placeholder.aspectRatio(place, contentMode: contentMode)
            } else {
                placeholder.frame(width: 160, height: 120)
            }
        }
        // Asked again when the computer comes online: a chat shown from the cache before it connects
        // gets its pictures once it does. A loaded picture is never fetched again.
        .task(id: [source.id, model.connection == .online ? "online" : "waiting"]) {
            if image == nil { image = drawn }
            guard image == nil else { return }
            let place = ChatPictures.shared.size(of: source)
            guard let data = await source.data(model) else { return }
            ChatPictures.shared.fetched(source)
            let size = maxPixels
            guard let loaded = await Task.detached(operation: { ImageData.thumbnail(data, maxPixels: size) }).value else { return }
            image = loaded
            guard inRow else { return }
            ChatPictures.shared.keep(loaded, of: source)
            if place?.hasShape(of: CGSize(width: loaded.width, height: loaded.height)) != true {
                Analytics.shared.capture(.chatPictureMoved(place == nil ? .unknown : .wrong))
            }
        }
    }

    private var placeholder: some View {
        RoundedRectangle(cornerRadius: Radius.l, style: .continuous)
            .fill(Palette.bubbleUser)
            .overlay { Image(systemName: "photo").foregroundStyle(Palette.tertiary) }
    }
}
