import CodyncKit
import SwiftUI

/// Brings the notes Claude Code keeps for the bot's folders into its memory: each folder's notes by type, checked
/// unless they came in before (or, when the bot doesn't remember the person, are about them); then what came in and
/// what was skipped, with why.
struct MemoryImportSheet: View {
    let memory: MemoryStore
    let rememberPerson: Bool
    @State private var sources: [MemoryImportSource]?
    @State private var picks: Set<MemoryImportPick> = []
    @State private var result: MemoryImportResult?
    @State private var importing = false
    @State private var error: String?

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Import from Claude Code") {
                if importing {
                    Spinner()
                } else if result == nil, sources?.isEmpty == false {
                    Button(L10n.fill(L10n.tr("Import {count}"), ["count": "\(picks.count)"]), action: bring)
                        .disabled(picks.isEmpty)
                }
            }
            CardForm {
                if let error {
                    CardSection { Text(L10n.tr(error)).foregroundStyle(Palette.danger).textSelection(.enabled) }
                }
                if let result {
                    outcome(result)
                } else if let sources {
                    if sources.isEmpty {
                        Text(L10n.tr("Claude Code has no memory for this bot's folders."))
                            .foregroundStyle(Palette.secondary)
                    }
                    ForEach(sources, id: \.folder) { source($0) }
                } else {
                    CardSection { Spinner() }
                }
            }
            .animation(Motion.layout, value: result)
            .animation(Motion.layout, value: sources)
        }
        .background(Palette.background)
        .task {
            do {
                let found = try await memory.importSources()
                picks = MemoryImportPick.defaults(found, rememberPerson: rememberPerson)
                withAnimation(Motion.layout) { sources = found }
            } catch {
                self.error = error.localizedDescription
            }
        }
    }

    private func source(_ source: MemoryImportSource) -> some View {
        CardSection((source.folder as NSString).lastPathComponent, footer: source.memory) {
            ForEach(source.groups, id: \.heading) { group in
                Text(L10n.tr(group.heading)).font(.footnote.weight(.semibold)).foregroundStyle(Palette.secondary)
                ForEach(group.notes, id: \.file) { note in row(note, in: source) }
            }
        }
    }

    private func row(_ note: MemoryImportNote, in source: MemoryImportSource) -> some View {
        let pick = MemoryImportPick(folder: source.folder, file: note.file)
        let checked = picks.contains(pick)
        return Button {
            withAnimation(Motion.layout) { picks.formSymmetricDifference([pick]) }
        } label: {
            HStack(spacing: Space.s10) {
                VStack(alignment: .leading, spacing: Space.s2) {
                    Text(note.description).foregroundStyle(Palette.text).lineLimit(3)
                    Text(caption(note)).font(.caption).foregroundStyle(Palette.secondary)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Image(systemName: "checkmark")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(Palette.text)
                    .opacity(checked ? 1 : 0)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(checked ? .isSelected : [])
    }

    private func caption(_ note: MemoryImportNote) -> String {
        let size = L10n.fill(L10n.tr("{count} tokens"), ["count": "\(note.tokens)"])
        return [size, "→ \(note.as)", note.imported ? L10n.tr("Imported") : nil].compactMap { $0 }.joined(separator: " · ")
    }

    private func outcome(_ result: MemoryImportResult) -> some View {
        CardSection {
            Text(L10n.fill(L10n.tr("Imported {count}, skipped {skipped}"),
                           ["count": "\(result.imported.count)", "skipped": "\(result.skipped.count)"]))
            ForEach(result.skipped, id: \.file) { skip in
                VStack(alignment: .leading, spacing: Space.s2) {
                    Text(skip.file).font(.footnote.monospaced())
                    Text(L10n.tr(skip.readable)).font(.caption).foregroundStyle(Palette.secondary)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }

    private func bring() {
        guard let sources, !importing else { return }
        importing = true
        // In the sheet's order, so notes come in as listed.
        let order = sources.flatMap { source in source.notes.map { MemoryImportPick(folder: source.folder, file: $0.file) } }
        Task {
            do {
                let done = try await memory.importNotes(order.filter(picks.contains))
                withAnimation(Motion.layout) { result = done }
            } catch {
                withAnimation(Motion.layout) { self.error = error.localizedDescription }
            }
            importing = false
        }
    }
}
