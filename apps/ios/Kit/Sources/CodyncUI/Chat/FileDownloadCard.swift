import CodyncKit
import SwiftUI
import UIKit

/// A file a bot shared: its picture (tap for full size) when it's an image, its name and size, and its Download button.
/// A PDF or text file opens in the app on a tap. Long-press for the message's menu; a picture's has Copy image and Copy name for Copy.
struct FileDownloadCard: View {
    let entry: Entry
    let file: SharedFile
    let menu: MessageMenu
    @Environment(BotStore.self) private var model
    @Environment(\.openImage) private var openImage
    @Environment(\.openFile) private var openFile
    @State private var audio = SharedAudio()

    private var source: ImageSource { .shared(file, entryId: entry.id, botId: entry.botId) }

    var body: some View {
        let download = model.fileDownloads.states[file.id]
        let caption = Self.detail(download, play: audio.state, elapsed: audio.elapsed, duration: audio.duration, size: file.size)
        VStack(alignment: .leading, spacing: Space.s12) {
            if file.showsAsImage { picture }
            row(caption: caption)
        }
        .padding(Space.s14)
        .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.l))
        .contentShape(RoundedRectangle(cornerRadius: Radius.l))
        // Only a card that opens takes the tap: on any other it stays the conversation's, which puts the keyboard away.
        .gesture(TapGesture().onEnded { preview() }, isEnabled: file.preview != nil)
        .contextActions(reactions: menu.reactions) {
            (file.preview == nil ? [] : [MenuItem("Preview", icon: "eye", action: preview)])
                + menu.items(copy: file.showsAsImage ? ImageCopy.menuItems(source, model: model) : menu.textCopy)
        }
        .onDisappear { audio.stop() }
        // One element reads the whole card; its buttons become named actions.
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(file.name), \(caption)")
        .accessibilityAction { firstAction() }
        .accessibilityActions {
            if file.preview != nil {
                Button(L10n.tr("Preview"), action: preview)
            }
            if file.playsInChat {
                Button(audio.state == .playing ? L10n.tr("Pause") : L10n.tr("Play"), action: play)
            }
            if file.showsAsImage {
                Button(L10n.tr("View"), action: view)
            }
            Button(L10n.tr(Self.action(download)), action: self.download)
        }
        .audioSeekAdjustable(file.playsInChat ? audio : nil)
    }

    /// What the card leads with (Android's and the desktop's first action).
    enum Lead { case play, view, preview, download }

    static func lead(_ file: SharedFile) -> Lead {
        if file.playsInChat { .play } else if file.showsAsImage { .view } else if file.preview != nil { .preview } else { .download }
    }

    /// A double tap runs what the card leads with (the voice-note bubble's double tap).
    private func firstAction() {
        switch Self.lead(file) {
        case .play: play()
        case .view: view()
        case .preview: preview()
        case .download: download()
        }
    }

    private func preview() { openFile(FilePreviewing(file: file, entryId: entry.id, botId: entry.botId)) }

    private func view() { openImage(ImageViewing(source: source, menu: menu)) }

    /// The picture itself; tap for full size.
    private var picture: some View {
        AttachmentImage(source, maxPixels: ChatPictures.rowPixels)
            .clipShape(RoundedRectangle(cornerRadius: Radius.s, style: .continuous))
            .contentShape(Rectangle())
            .onTapGesture { view() }
            .accessibilityLabel(file.name)
            .accessibilityAddTraits(.isButton)
            .frame(maxWidth: .infinity, maxHeight: 280, alignment: .leading)
    }

    private func row(caption: String) -> some View {
        HStack(spacing: Space.s12) {
            if file.playsInChat { playButton } else {
                Image(systemName: AttachmentIcon.symbol(file.name)).font(.system(size: 24)).foregroundStyle(Palette.secondary)
                    .frame(width: 24)
            }
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(file.name).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(2)
                Text(caption).font(.caption2).foregroundStyle(audio.state == .failed ? Palette.danger : Palette.secondary)
                if audio.duration != nil { progress }
            }
            Spacer(minLength: 0)
            Button(action: download) {
                Image(systemName: Self.symbol(model.fileDownloads.states[file.id]))
                    .font(.system(size: 20)).frame(width: 44, height: 44).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text(verbatim: L10n.tr(Self.action(model.fileDownloads.states[file.id])) + " " + file.name))
        }
    }

    /// A voice note's play/pause, in place of its file icon. The shared button's 44 pt hit area overflows the
    /// 24 pt glyph's slot, so the name lines up with the other file cards.
    private var playButton: some View {
        AudioPlayButton(state: audio.state, action: play).padding(-Space.s10)
    }

    /// The position in the sound, once its length is known.
    private var progress: some View {
        AudioProgress(elapsed: audio.elapsed, duration: audio.duration ?? 1, seek: audio.seek).padding(.top, Space.s4)
    }

    private func play() {
        Task { await audio.toggle(file, entryId: entry.id, model: model) }
    }

    private func download() {
        Motion.animate { model.fileDownloads.toggle(client: model.client, entryId: entry.id, botId: entry.botId, file: file) }
    }

    /// What the Download button does now (its label).
    static func action(_ state: FileDownloads.State?) -> String {
        switch state {
        case .downloading: "Cancel download"
        case .failed: "Retry download"
        case .saved: "Save again"
        case nil: "Download"
        }
    }

    static func symbol(_ state: FileDownloads.State?) -> String {
        if case .downloading = state { return "xmark" }
        return "arrow.down.to.line"
    }

    /// What the card says under the name: a failed play, then the download, then the sound's position, then its size.
    static func detail(_ download: FileDownloads.State?, play: SharedAudio.State = .idle,
                       elapsed: TimeInterval = 0, duration: TimeInterval? = nil, size bytes: Int64) -> String {
        if play == .failed { return L10n.tr("Couldn't play. Tap to retry.") }
        let size = ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file)
        switch download {
        case .downloading(let received):
            let received = ByteCountFormatter.string(fromByteCount: received, countStyle: .file)
            return L10n.tr("{received} of {size}")
                .replacingOccurrences(of: "{received}", with: received)
                .replacingOccurrences(of: "{size}", with: size)
        case .failed(let message): return "\(L10n.tr(message)) \(L10n.tr("Tap to retry."))"
        case .saved, nil: break
        }
        if let duration { return "\(SharedAudio.timeText(elapsed)) / \(SharedAudio.timeText(duration))" }
        if case .saved = download { return "\(size) · \(L10n.tr("Downloaded"))" }
        return size
    }
}

extension View {
    /// The share sheet for a file of this chat once it's downloaded (`FileDownloads.export`). Off (`active`) while
    /// a sheet over this view presents it instead.
    func fileExportSheet(_ model: BotStore, botId: String, active: Bool = true) -> some View {
        codyncSheet(item: Binding<FileDownloads.Export?>(get: {
            guard active, let item = model.fileDownloads.export, item.botId == botId else { return nil }
            return item
        }, set: { if $0 == nil { model.fileDownloads.dismissExport() } })) { item in
            FileExportSheet(url: item.url) { model.fileDownloads.dismissExport() }
        }
    }
}

/// iOS owns save/export destinations through its native share sheet; a picture also gets Save Image (`FileExportItems`).
struct FileExportSheet: UIViewControllerRepresentable {
    let url: URL
    let completed: () -> Void
    func makeUIViewController(context: Context) -> UIActivityViewController {
        let controller = UIActivityViewController(activityItems: FileExportItems.items(url), applicationActivities: nil)
        controller.completionWithItemsHandler = { _, _, _, _ in completed() }
        return controller
    }
    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}
