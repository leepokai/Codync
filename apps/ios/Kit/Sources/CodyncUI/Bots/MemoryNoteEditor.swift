import CodyncKit
import SwiftUI

/// Writes a new note (its name, description and body) or a file as it is, `MEMORY.md` included. When
/// the file changed meanwhile the draft stays, beside the file as it is now: use theirs, or save mine over it.
struct MemoryNoteEditor: View {
    enum Mode: Hashable, CustomStringConvertible {
        case new
        /// A file as it is.
        case file(String)

        var description: String {
            switch self {
            case .new: "new"
            case .file(let name): name
            }
        }
    }

    let memory: MemoryStore
    let mode: Mode
    let shared: Bool
    @Environment(\.dismissModal) private var dismiss
    @State private var name = ""
    @State private var summary = ""
    @State private var text = ""
    /// The hash the draft was made on; nil for a new note.
    @State private var base: String?
    @State private var loaded = false
    @State private var saving = false
    @State private var error: String?
    @State private var conflict: MemoryConflict?

    private static let noteCap = 2000

    private var file: String {
        switch mode {
        case .new: name.trimmingCharacters(in: .whitespaces)
        case .file(let name): name
        }
    }

    private var tokens: Int { memoryTokens(summary + "\n" + text) }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(mode == .new ? "New note" : file) {
                if saving {
                    Spinner()
                } else {
                    IconButton("Save", systemImage: "checkmark") { save(over: conflict?.hash ?? base) }
                        .disabled(!loaded || file.isEmpty || (mode == .new && summary.trimmingCharacters(in: .whitespaces).isEmpty))
                }
            }
            CardForm {
                if let conflict { changed(conflict) }
                if let error {
                    CardSection { Text(L10n.tr(error)).foregroundStyle(Palette.danger).textSelection(.enabled) }
                }
                fields
            }
            .textFieldStyle(.plain)
            .animation(Motion.layout, value: conflict)
            .animation(Motion.layout, value: error)
        }
        .background(Palette.background)
        .task { await read() }
    }

    @ViewBuilder private var fields: some View {
        if mode == .new {
            CardSection("Name") {
                TextField("topic/name.md", text: $name)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
            }
            CardSection("Description") {
                TextField(L10n.tr("When the bot should read it"), text: $summary, axis: .vertical).lineLimit(1...3)
            }
        }
        CardSection(mode == .new ? "Body" : nil, footer: footer) {
            TextField("", text: $text, axis: .vertical)
                .lineLimit(10...40)
                .font(.footnote.monospaced())
                .autocorrectionDisabled()
                .disabled(!loaded)
                .accessibilityIdentifier("memory-editor-text")
        }
    }

    private var footer: String {
        file == "MEMORY.md"
            ? L10n.tr("Lines you delete are forgotten: neither the bot nor dreaming writes them back.")
            : L10n.fill(L10n.tr("{count} / 2,000 tokens"), ["count": tokens.formatted()])
    }

    /// The file as it is now, with what to do about the draft.
    private func changed(_ conflict: MemoryConflict) -> some View {
        CardSection("Changed meanwhile") {
            Text(conflict.content ?? L10n.tr("Deleted."))
                .font(.footnote.monospaced())
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: Space.s12) {
                Button(L10n.tr("Use theirs")) { Task { await read() } }
                    .buttonStyle(.secondary)
                Button(L10n.tr("Save mine")) { save(over: conflict.hash) }
                    .buttonStyle(.primary)
            }
            .disabled(saving)
        }
    }

    /// The file as it is now into the draft.
    private func read() async {
        guard mode != .new else {
            loaded = true
            return
        }
        // Unread, it stays closed to typing and saving: an empty draft would look like the file was wiped.
        guard let detail = await memory.file(file, shared: shared) else {
            error = memory.error
            return
        }
        withAnimation(Motion.layout) {
            conflict = nil
            base = detail.hash
            text = detail.content ?? ""
            loaded = true
        }
    }

    private func save(over base: String?) {
        guard !saving else { return }
        saving = true
        let edit: MemoryEdit = mode == .new
            ? .note(file: file, base: base, description: summary.trimmingCharacters(in: .whitespacesAndNewlines), body: text)
            : .content(file: file, base: base, content: text)
        Task {
            switch await memory.edit(edit, shared: shared) {
            case .saved: dismiss()
            case .conflict(let now):
                withAnimation(Motion.layout) {
                    error = nil
                    conflict = now
                }
            case .failed(let message): withAnimation(Motion.layout) { error = message }
            }
            saving = false
        }
    }
}

/// A note's recent versions, who made each and when; one picked is brought back.
struct MemoryHistoryView: View {
    let memory: MemoryStore
    let file: String
    let shared: Bool
    @Environment(BotStore.self) private var host
    @Environment(\.dismissModal) private var dismiss
    @State private var detail: MemoryFileDetail?

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(title: { Text(file) }, trailing: { EmptyView() })
            CardForm {
                if let detail {
                    CardSection("History") {
                        ForEach(detail.versions ?? []) { version in row(version, current: detail.content) }
                    }
                } else {
                    CardSection { Spinner() }
                }
            }
        }
        .background(Palette.background)
        .task { detail = await memory.file(file, shared: shared) }
    }

    private func row(_ version: MemoryFileVersion, current: String?) -> some View {
        HStack(spacing: Space.s8) {
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(who(version))
                Text(Date(milliseconds: version.at).formatted(.relative(presentation: .named)))
                    .font(.caption).foregroundStyle(Palette.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if version.content != nil, version.content != current {
                IconButton("Bring back this version", systemImage: "arrow.uturn.backward") {
                    memory.editInPlace(.restore(file: file, version: version.id), shared: shared)
                    dismiss()
                }
                .disabled(memory.busy)
            }
        }
        .padding(.vertical, Space.s4)
    }

    private func who(_ version: MemoryFileVersion) -> String {
        let by = switch version.author {
        case "user", "app": L10n.tr("You")
        case "bot": host.bots[version.authorBot ?? ""]?.name ?? L10n.tr("A bot")
        case "dream": L10n.tr("Dreaming")
        case "imported": L10n.tr("Imported")
        default: L10n.tr("This computer")
        }
        let template = switch version.cause {
        case "delete": "{name} deleted it"
        case "restore": "{name} brought back a version"
        case "undo": "{name} undid a change"
        default: "{name} changed it"
        }
        return L10n.fill(L10n.tr(template), ["name": by])
    }
}
