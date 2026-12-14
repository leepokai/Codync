import CodyncKit
import SwiftUI

/// What the memory screen opens over itself.
enum MemorySheet: Identifiable {
    case info(MemoryCard.Info)
    /// A note to read.
    case read(String, shared: Bool)
    /// A new note, or a file to edit.
    case note(MemoryNoteEditor.Mode, shared: Bool)
    case importClaude

    var id: String {
        switch self {
        case .info(let info): "info-\(info)"
        case let .read(name, shared): "read-\(shared)-\(name)"
        case let .note(mode, shared): "note-\(shared)-\(mode)"
        case .importClaude: "import"
        }
    }
}

/// What a memory screen sheet shows.
struct MemorySheetContent: View {
    let sheet: MemorySheet
    let memory: MemoryStore
    let bot: Bot?
    @Environment(BotStore.self) private var host

    var body: some View {
        switch sheet {
        case .info(.harness):
            if let bot {
                MemoryInfoSheet.harness(host.backendName(bot.backend), access: bot.harnessMemoryShared == true
                    ? .shared : bot.backend == "claude" ? .readable : .hidden)
            }
        case .info(.dreams): MemoryInfoSheet.dreams
        case let .read(name, shared): MemoryFileView(memory: memory, name: name, shared: shared)
        case let .note(mode, shared): MemoryNoteEditor(memory: memory, mode: mode, shared: shared)
        case .importClaude: MemoryImportSheet(memory: memory, rememberPerson: bot?.remembersPerson ?? true)
        }
    }
}
