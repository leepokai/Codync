import CodyncKit
import SwiftUI

/// What the memory screen opens over itself.
enum MemorySheet: Identifiable {
    case info(MemoryCard.Info)
    /// Add a line (`old` nil) or change one.
    case line(shared: Bool, old: String?)
    /// Move a line into a note the user names.
    case moveTo(shared: Bool, fact: String)
    case note(MemoryNoteEditor.Mode, shared: Bool)
    case importClaude
    case source(MemoryEntry.Source)

    var id: String {
        switch self {
        case .info(let info): "info-\(info)"
        case let .line(shared, old): "line-\(shared)-\(old ?? "")"
        case let .moveTo(shared, fact): "move-\(shared)-\(fact)"
        case let .note(mode, shared): "note-\(shared)-\(mode)"
        case .importClaude: "import"
        case .source(let source): "source-\(source.at)"
        }
    }
}

/// The `⋯` at the end of a memory row or heading: the system menu of `items`.
struct MemoryMoreMenu: View {
    let items: () -> [MenuItem]

    var body: some View {
        DropdownMenu(items: items) {
            Image(systemName: "ellipsis")
                .font(.system(size: 15, weight: .medium))
                .foregroundStyle(Palette.secondary)
                .frame(width: 36, height: 36)
                .contentShape(Rectangle())
        }
        .accessibilityLabel(L10n.tr("More"))
    }
}

/// The rows of the memory screen's menus.
@MainActor enum MemoryMenus {
    /// A layer heading's `⋯`.
    static func layer(shared: Bool, open: @escaping (MemorySheet) -> Void) -> [MenuItem] {
        [
            MenuItem("Add a line", icon: "plus") { open(.line(shared: shared, old: nil)) },
            MenuItem("New note", icon: "doc.badge.plus") { open(.note(.new, shared: shared)) },
            MenuItem("Edit MEMORY.md", icon: "square.and.pencil") { open(.note(.main, shared: shared)) },
        ] + (shared ? [] : [MenuItem("Import from Claude Code", icon: "square.and.arrow.down", divider: true) { open(.importClaude) }])
    }

    /// A fact's `⋯` and long press: `notes` are the layer's notes it can move to.
    static func fact(_ entry: MemoryEntry, shared: Bool, notes: [String], memory: MemoryStore,
                     open: @escaping (MemorySheet) -> Void, forget: @escaping () -> Void) -> [MenuItem] {
        let move = notes.map { name in
            MenuItem(name, icon: "doc.text", verbatim: true) {
                memory.editInPlace(.line(old: entry.text, new: nil, to: name), shared: shared)
            }
        } + [MenuItem("New note", icon: "doc.badge.plus", divider: !notes.isEmpty) { open(.moveTo(shared: shared, fact: entry.text)) }]
        return [MenuItem("Edit", icon: "pencil") { open(.line(shared: shared, old: entry.text)) }]
            + (entry.source.map { source in [MenuItem("Source message", icon: "text.bubble") { open(.source(source)) }] } ?? [])
            + [
                MenuItem("Move to a note", icon: "arrow.right.doc.on.clipboard", submenu: move),
                MenuItem("Forget", icon: "trash", destructive: true, divider: true, action: forget),
            ]
    }
}

/// What a memory row's sheet shows.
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
        case let .line(shared, old):
            RenameSheet(old == nil ? "Add a line" : "Edit line", prompt: "One short fact", name: old ?? "") { text in
                try await memory.editFromSheet(.line(old: old, new: text), shared: shared)
            }
        case let .moveTo(shared, fact):
            RenameSheet("Move to a note", prompt: "topic/name.md", name: "") { name in
                try await memory.editFromSheet(.line(old: fact, new: nil, to: name), shared: shared)
            }
        case let .note(mode, shared): MemoryNoteEditor(memory: memory, mode: mode, shared: shared)
        case .importClaude: MemoryImportSheet(memory: memory, rememberPerson: bot?.remembersPerson ?? true)
        case .source(let source): MemorySourceView(source: source)
        }
    }
}

/// The message a memory was learned from.
struct MemorySourceView: View {
    let source: MemoryEntry.Source

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Source message")
            CardForm {
                CardSection(footer: Date(milliseconds: source.at).formatted(date: .abbreviated, time: .shortened)) {
                    Text(source.text).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
        .background(Palette.background)
    }
}
