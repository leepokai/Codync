import CodyncKit
import SwiftUI

/// One layer's long-form notes, under its entries: name, description, size and date, marked past a cap. A note opens
/// to read; its `⋯` edits, renames, deletes it or brings back a version.
struct MemoryFilesList: View {
    let memory: MemoryStore
    let files: MemoryFiles
    let shared: Bool
    @State private var open: Sheet?
    @State private var deleting: MemoryFile?
    @Environment(\.noteLines) private var noteLines
    @Environment(BotStore.self) private var host

    /// What a note's row opens.
    enum Sheet: Identifiable {
        case read(String), edit(String), rename(MemoryFile), history(String)

        var id: String {
            switch self {
            case .read(let name): "read-\(name)"
            case .edit(let name): "edit-\(name)"
            case .rename(let file): "rename-\(file.name)"
            case .history(let name): "history-\(name)"
            }
        }
    }

    var body: some View {
        let live = (shared ? files.yours : files.bot).files.filter { !$0.deleted }
        Text(L10n.tr("Notes")).font(.footnote.weight(.semibold)).foregroundStyle(Palette.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.top, 6)
            .codyncSheet(item: $open) { sheet in content(sheet) }
            .confirmation("Delete this note?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                          message: "No bot or dreaming will write it back.") {
                // Taken now: the system dialog clears `deleting` before it runs the action.
                let target = deleting
                return [DialogAction("Delete", destructive: true) {
                    if let file = target { memory.editInPlace(.delete(file: file.name, base: file.hash), shared: shared) }
                }]
            }
        if live.isEmpty {
            Text(L10n.tr("Longer notes, one topic each. The bot reads one when its topic comes up."))
                .font(.footnote).foregroundStyle(Palette.tertiary)
        }
        ForEach(live) { file in row(file, cap: files.cap) }
    }

    @ViewBuilder private func content(_ sheet: Sheet) -> some View {
        switch sheet {
        case .read(let name): MemoryFileView(memory: memory, target: MemoryFileTarget(name: name, shared: shared))
        case .edit(let name): MemoryNoteEditor(memory: memory, mode: .note(name), shared: shared)
        case .rename(let file):
            RenameSheet("Rename", prompt: "topic/name.md", name: file.name) { to in
                try await memory.editFromSheet(.rename(file: file.name, to: to, base: file.hash), shared: shared)
            }
        case .history(let name): MemoryHistoryView(memory: memory, file: name, shared: shared)
        }
    }

    private func menu(_ file: MemoryFile) -> [MenuItem] {
        let show = { (sheet: Sheet) in withAnimation(Motion.layout) { open = sheet } }
        return [
            MenuItem("Edit", icon: "pencil") { show(.edit(file.name)) },
            MenuItem("Rename", icon: "character.cursor.ibeam") { show(.rename(file)) },
            MenuItem("History", icon: "clock.arrow.circlepath") { show(.history(file.name)) },
            MenuItem("Delete", icon: "trash", destructive: true, divider: true) { withAnimation(Motion.layout) { deleting = file } },
        ]
    }

    private func row(_ file: MemoryFile, cap: Int) -> some View {
        HStack(alignment: .top, spacing: 4) {
            link(file, cap: cap)
            if host.editsMemory { MemoryMoreMenu { menu(file) } }
        }
        .contextActions { host.editsMemory ? menu(file) : [] }
    }

    private func link(_ file: MemoryFile, cap: Int) -> some View {
        Button {
            withAnimation(Motion.layout) { open = .read(file.name) }
        } label: {
            VStack(alignment: .leading, spacing: 4) {
                Label(file.name, systemImage: "doc.text")
                if let description = file.description {
                    Text(description).font(.footnote).foregroundStyle(Palette.secondary).lineLimit(noteLines)
                }
                Text("\(file.tokens) tokens\(file.tokens > cap ? ", over the \(cap) cap" : "") · \(Date(milliseconds: file.updatedAt).formatted(.relative(presentation: .named)))")
                    .font(.caption)
                    .foregroundStyle(file.tokens > cap ? Palette.attention : Palette.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .padding(.vertical, 6)
    }
}

/// The note a sheet opens.
struct MemoryFileTarget: Identifiable {
    let name: String
    let shared: Bool
    var id: String { "\(shared)-\(name)" }
}

/// One note, to read.
struct MemoryFileView: View {
    let memory: MemoryStore
    let target: MemoryFileTarget
    @State private var detail: MemoryFileDetail?

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(target.name)
            CardForm {
                if let error = memory.error {
                    CardSection { Text(L10n.tr(error)).foregroundStyle(Palette.danger).textSelection(.enabled) }
                }
                if let detail {
                    CardSection(footer: detail.path) {
                        Text(detail.content ?? "Deleted.")
                            .font(.footnote.monospaced())
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                } else {
                    CardSection { Text(L10n.tr("Loading…")).foregroundStyle(Palette.secondary) }
                }
            }
        }
        .background(Palette.background)
        .task { detail = await memory.file(target.name, shared: target.shared) }
    }
}
