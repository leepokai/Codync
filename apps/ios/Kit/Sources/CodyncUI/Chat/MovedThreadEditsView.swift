import CodyncKit
import SwiftUI
import UniformTypeIdentifiers

struct MovedThreadEditsView: View {
    let replacement: WorkThread
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var deleting: String?

    private var drafts: [MovedThreadEdit] { model.movedThreadEdits(for: replacement) }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Draft kept")
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    ForEach(drafts) { draft in
                        VStack(alignment: .leading, spacing: 8) {
                            if !draft.text.isEmpty { Text(verbatim: draft.text).textSelection(.enabled) }
                            ForEach(draft.files) { file in attachment(file, edit: draft.id) }
                            IconButton("Delete", systemImage: "trash") { deleting = draft.id }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
                .padding(16)
            }
        }
        .background(Palette.background)
        .confirmation("Discard the draft and its attachments?", isPresented: Binding(
            get: { deleting != nil }, set: { if !$0 { deleting = nil } }
        )) {
            guard let id = deleting else { return [] }
            return [DialogAction("Delete", destructive: true) {
                Motion.animate { model.discardMovedThreadEdit(id, for: replacement) }
            }]
        }
        .onChange(of: drafts.isEmpty) { _, empty in if empty { dismiss() } }
    }

    private func attachment(_ file: OutgoingFile, edit: String) -> some View {
        let store = model, id = file.id, target = replacement
        let item = MovedEditAttachment(name: file.name) {
            try await store.movedThreadEditFile(id, edit: edit, for: target)
        }
        return ShareLink(item: item, preview: SharePreview(file.name)) {
            Label(file.name, systemImage: "square.and.arrow.up")
        }
        .buttonStyle(PressScale())
        .foregroundStyle(Palette.secondary)
    }
}

private struct MovedEditAttachment: Transferable {
    let name: String
    let load: @Sendable () async throws -> Data

    static var transferRepresentation: some TransferRepresentation {
        DataRepresentation(exportedContentType: .data) { try await $0.load() }
            .suggestedFileName { $0.name }
    }
}
