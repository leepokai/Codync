import CodyncKit
import SwiftUI

/// The permission control at the bottom right of a model panel (the desktop's `useModeMenu`): the modes the agent's
/// list gives (`ModeChoice`), each with its icon and what it does, the one `mode` shows as on the button. Only Codync's
/// own names are translated. A pick sets the mode; an unlisted one changes nothing. A settings card has it as a row of
/// its own (`outlined`).
struct ModeMenu: View {
    @Binding var mode: String?
    /// The agent's model list; nil while it loads.
    let catalog: AgentModels?
    /// What the agent calls `mode`, where its list may lack it.
    var name: String?
    /// An outlined pill, as a settings row's value (`ChoicePicker`).
    var outlined = false

    var body: some View {
        let (all, selected) = ModeChoice.choices(mode: mode, catalog: catalog, name: name)
        DropdownMenu {
            all.map { choice in
                MenuItem(choice.shownLabel, icon: choice.icon, selected: choice.id == selected.id, verbatim: true, detail: choice.shownNote) {
                    if choice.listed { mode = choice.id }
                }
            }
        } label: {
            if outlined {
                MenuValueLabel(selected.shownLabel, icon: selected.icon)
            } else {
                PanelChipLabel(icon: selected.icon, value: selected.shownLabel)
            }
        }
        .accessibilityLabel(L10n.tr("Permissions"))
        .accessibilityValue(selected.shownLabel)
        .help(L10n.tr("Permissions"))
        .accessibilityIdentifier("permissions-menu")
    }
}

/// The bot's mode shown, not chosen (`PanelMenus` while a fallback runs), named as its own agent's list has it.
struct ModeValue: View {
    let mode: String?
    /// The bot's own agent's model list; nil while it loads.
    let catalog: AgentModels?
    /// What the agent calls `mode`, where its list may lack it.
    var name: String?

    var body: some View {
        let selected = ModeChoice.choices(mode: mode, catalog: catalog, name: name).selected
        PanelChipLabel(icon: selected.icon, value: selected.shownLabel, chevron: false)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(L10n.tr("Permissions"))
            .accessibilityValue(selected.shownLabel)
            .accessibilityIdentifier("locked-permissions")
    }
}

/// A menu's button at the bottom of a model panel: an icon, the value and a chevron for the menu opening upward.
struct PanelChipLabel: View {
    let icon: String
    let value: String
    /// False for a value shown, not chosen.
    var chevron = true

    var body: some View {
        HStack(spacing: Space.s6) {
            Image(systemName: icon).font(.caption)
            Text(verbatim: value).multilineTextAlignment(.leading)
            if chevron { Image(systemName: "chevron.up").font(.caption2.weight(.semibold)).foregroundStyle(Palette.tertiary) }
        }
        .font(.subheadline)
        .foregroundStyle(Palette.secondary)
        .frame(minHeight: 32)
        .contentShape(Rectangle())
    }
}

extension ModeChoice {
    /// Its name as the control shows it: Codync's own translated, the agent's as it gives it.
    var shownLabel: String { codync ? L10n.tr(label) : label }
    /// What it does, translated likewise.
    var shownNote: String? { codync ? note.map { L10n.tr($0) } : note }
}
