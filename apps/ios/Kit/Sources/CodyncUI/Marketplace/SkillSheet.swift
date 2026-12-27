import CodyncKit
import SwiftUI

/// The skill a details sheet shows: an installed one, or one from the catalog.
struct SkillRef: Identifiable {
    let id: String
    let name: String
    let description: String
    /// The catalog skill; `nil` for an installed skill.
    var catalog: MarketSkill?
    /// A catalog skill's folder in anthropics/skills.
    var source: String? { catalog?.source }

    init(_ skill: InstalledSkill) {
        (id, name, description) = (skill.id, skill.name, skill.description)
    }

    init(_ skill: MarketSkill) {
        (id, name, description, catalog) = ("catalog/\(skill.source)", skill.name, skill.description, skill)
    }

    /// What the host's `skillDetails` looks it up by.
    var request: [String: String] { source.map { ["source": $0] } ?? ["id": id] }
}

/// A skill's details (desktop `SkillSheet`): what it tells the bot, its `SKILL.md`, with Add
/// while it isn't installed.
struct SkillSheet: View {
    let skill: SkillRef
    @Environment(BotStore.self) private var model
    @State private var markdown: String?
    @State private var error: String?
    @State private var adding = false

    private var added: Bool {
        guard let catalog = skill.catalog else { return true }
        return model.hasSkill(catalog)
    }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(skill.name) {
                if added {
                    Image(systemName: "checkmark")
                        .font(.subheadline.weight(.semibold))
                        .fixedTextSize()
                        .foregroundStyle(Palette.secondary)
                        .frame(width: 32)
                        .accessibilityLabel(L10n.tr("Added"))
                } else if adding {
                    Spinner()
                } else {
                    IconButton("Add", systemImage: "plus") { add() }
                }
            }
            CardForm {
                if !skill.description.isEmpty {
                    CardSection {
                        Text(skill.description).font(.subheadline).foregroundStyle(Palette.secondary)
                    }
                }
                CardSection("Instructions", footer: added ? "Bots read these before using the skill." : "Add it to let bots use these instructions.") {
                    if let markdown {
                        if markdown.isEmpty {
                            Text(L10n.tr("No instructions.")).foregroundStyle(Palette.secondary)
                        } else {
                            MarkdownText(markdown).textSelection(.enabled)
                        }
                    } else if error == nil {
                        Spinner()
                    }
                }
                if let error {
                    CardSection {
                        Text(L10n.tr(error)).font(.footnote).foregroundStyle(Palette.danger)
                    }
                }
            }
        }
        .background(Palette.background)
        .task {
            do {
                markdown = try await model.skillDetails(skill)
            } catch {
                self.error = error.localizedDescription
            }
        }
    }

    private func add() {
        guard let source = skill.source else { return }
        adding = true
        error = nil
        Task {
            do {
                try await model.installSkill(source: source)
            } catch {
                self.error = error.localizedDescription
            }
            adding = false
        }
    }
}
