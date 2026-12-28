import CodyncKit
import SwiftUI

/// One layer's notes as folders, closed until tapped. A note opens to read; a long press renames or deletes it, or
/// brings back a version.
struct MemoryFilesList: View {
    let memory: MemoryStore
    let files: MemoryFiles
    let shared: Bool
    let open: (MemorySheet) -> Void
    @State private var expanded: Set<String> = []
    @State private var action: MemoryNoteAction?
    @Environment(BotStore.self) private var host

    private static let chevron: CGFloat = 12
    /// One folder deeper: under its folder's name.
    private static let indent = chevron + Space.s6

    var body: some View {
        let live = (shared ? files.yours : files.bot).files.filter { !$0.deleted }
        CardSection("Notes") {
            if live.isEmpty {
                Text(L10n.tr("Longer notes, one topic each. The bot reads one when its topic comes up."))
                    .font(.footnote).foregroundStyle(Palette.tertiary)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            ForEach(memoryTree(live, open: expanded)) { row in
                switch row {
                case let .folder(path, name, count, depth): folder(path, name: name, count: count, depth: depth)
                case let .note(file, name, depth): note(file, name: name, depth: depth, cap: files.cap)
                }
            }
        } accessory: {
            if !live.isEmpty { Text(AppFormat.number(live.count)).font(.caption).foregroundStyle(Palette.tertiary) }
            if host.editsMemory {
                IconButton("New note", systemImage: "plus") { open(.note(.new, shared: shared)) }
            }
        }
        .memoryNoteActions($action, memory: memory, shared: shared)
    }

    private func folder(_ path: String, name: String, count: Int, depth: Int) -> some View {
        let isOpen = expanded.contains(path)
        return Button {
            withAnimation(Motion.layout) { expanded.formSymmetricDifference([path]) }
        } label: {
            HStack(spacing: Space.s6) {
                Image(systemName: "chevron.right")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(Palette.tertiary)
                    .rotationEffect(.degrees(isOpen ? 90 : 0))
                    .frame(width: Self.chevron)
                Text("\(name)/").fontWeight(.medium)
                Spacer(minLength: Space.s8)
                Text(AppFormat.number(count)).foregroundStyle(Palette.tertiary)
            }
            .padding(.leading, CGFloat(depth) * Self.indent)
            .padding(.vertical, Space.s4)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityValue(L10n.tr(isOpen ? "Expanded" : "Collapsed"))
    }

    private func note(_ file: MemoryFile, name: String, depth: Int, cap: Int) -> some View {
        Button {
            open(.read(file.name, shared: shared))
        } label: {
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(name)
                if let description = file.description {
                    Text(description).font(.footnote).foregroundStyle(Palette.secondary).lineLimit(2)
                }
                if file.tokens > cap {
                    Text(L10n.fill(L10n.tr("{tokens} tokens, over the recommended {cap}"), ["tokens": AppFormat.number(file.tokens), "cap": AppFormat.number(cap)])).font(.caption).foregroundStyle(Palette.attention)
                }
            }
            .padding(.leading, CGFloat(depth + 1) * Self.indent)
            .padding(.vertical, Space.s4)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .contextActions { host.editsMemory ? MemoryNoteAction.menu(file) { next in withAnimation(Motion.layout) { action = next } } : [] }
    }
}

/// What the user asked of a note from its menu.
enum MemoryNoteAction: Identifiable {
    case rename(MemoryFile), history(String), delete(MemoryFile)

    var id: String {
        switch self {
        case .rename(let file): "rename-\(file.name)"
        case .history(let name): "history-\(name)"
        case .delete(let file): "delete-\(file.name)"
        }
    }

    @MainActor static func menu(_ file: MemoryFile, ask: @escaping (MemoryNoteAction) -> Void) -> [MenuItem] {
        [
            MenuItem("Rename", icon: "character.cursor.ibeam") { ask(.rename(file)) },
            MenuItem("History", icon: "clock.arrow.circlepath") { ask(.history(file.name)) },
            MenuItem("Delete", icon: "trash", destructive: true, divider: true) { ask(.delete(file)) },
        ]
    }
}

private struct MemoryNoteActions: ViewModifier {
    @Binding var action: MemoryNoteAction?
    let memory: MemoryStore
    let shared: Bool
    /// The note was renamed or deleted: a page showing it closes.
    let gone: @MainActor () -> Void

    func body(content: Content) -> some View {
        content
            .codyncSheet(item: Binding(get: { if case .delete = action { nil } else { action } }, set: { action = $0 })) { action in
                switch action {
                case .rename(let file):
                    RenameSheet("Rename", prompt: "topic/name.md", name: file.name) { to in
                        if try await memory.editFromSheet(.rename(file: file.name, to: to, base: file.hash), shared: shared) {
                            gone()
                        }
                    }
                case .history(let name): MemoryHistoryView(memory: memory, file: name, shared: shared)
                case .delete: EmptyView()
                }
            }
            .confirmation("Delete this note?", isPresented: Binding(
                get: { if case .delete = action { true } else { false } }, set: { if !$0 { action = nil } }
            ), message: "No bot or dreaming will write it back.") {
                // Taken now: the system dialog clears `action` before it runs the button's.
                let target = action
                return [DialogAction("Delete", destructive: true) {
                    guard case .delete(let file) = target else { return }
                    memory.editInPlace(.delete(file: file.name, base: file.hash), shared: shared, saved: gone)
                }]
            }
    }
}

extension View {
    func memoryNoteActions(_ action: Binding<MemoryNoteAction?>, memory: MemoryStore, shared: Bool,
                           gone: @escaping @MainActor () -> Void = {}) -> some View {
        modifier(MemoryNoteActions(action: action, memory: memory, shared: shared, gone: gone))
    }
}

/// One note, whole: a tap edits it.
struct MemoryFileView: View {
    let memory: MemoryStore
    let name: String
    let shared: Bool
    @State private var detail: MemoryFileDetail?
    @State private var editing = false
    @State private var action: MemoryNoteAction?
    @Environment(\.dismissModal) private var dismiss
    @Environment(BotStore.self) private var host

    private var file: MemoryFile? {
        (shared ? memory.view?.files?.yours : memory.view?.files?.bot)?.files.first { $0.name == name && !$0.deleted }
    }

    private var folder: String? {
        name.lastIndex(of: "/").map { String(name[...$0]) }
    }

    private func edit() {
        withAnimation(Motion.layout) { editing = true }
    }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(title: { Text(name.split(separator: "/").last.map(String.init) ?? name) }) {
                if host.editsMemory, let file {
                    DropdownMenu(items: { MemoryNoteAction.menu(file) { next in withAnimation(Motion.layout) { action = next } } }) {
                        Image(systemName: "ellipsis")
                    }
                    .accessibilityLabel(L10n.tr("More"))
                }
            }
            CardForm {
                if let error = memory.error {
                    CardSection { Text(L10n.tr(error)).foregroundStyle(Palette.danger).textSelection(.enabled) }
                }
                // A rename or delete from this page that was refused: the memory page's notice is under the sheet.
                if let notice = memory.notice {
                    CardSection { Text(L10n.tr(notice)).foregroundStyle(Palette.attention) }
                }
                if let detail {
                    CardSection(folder) {
                        if let content = detail.content {
                            MemoryText(content: content, edit: host.editsMemory ? { edit() } : nil)
                        } else {
                            Text(L10n.tr("Deleted.")).foregroundStyle(Palette.secondary)
                        }
                    }
                } else {
                    CardSection { Text(L10n.tr("Loading…")).foregroundStyle(Palette.secondary) }
                }
            }
        }
        .background(Palette.background)
        // Read again when the note changes (an edit made here, or the bot's).
        .task(id: file?.hash) { detail = await memory.file(name, shared: shared) }
        .codyncSheet(isPresented: $editing) { MemoryNoteEditor(memory: memory, mode: .file(name), shared: shared) }
        .memoryNoteActions($action, memory: memory, shared: shared) { dismiss() }
    }
}
