import CodyncKit
import SwiftUI

/// A model panel's bottom row (the desktop's footer): when the chat is summarized in the middle (`CompactionPicker`)
/// and the permissions at the right end (`ModeMenu`), each where this place can change it; a plan thread's permissions
/// read Read only, not a choice. Only the permissions' label gives way on a narrow screen. While a fallback runs they
/// are the bot's own settings, shown as they are (`locked`), with where they change under them.
struct PanelMenus: View {
    var compaction: Binding<CompactionThreshold>?
    /// The saved bot: its window's sizes and the size its agent compacts at by the user's settings.
    var bot: Bot?
    var mode: Binding<String?>?
    /// A plan thread's: Read only in the menu's place.
    var readOnly = false
    /// The agent's model list; nil while it loads.
    let catalog: AgentModels?
    /// Shown, not chosen here (a fallback runs): where they change.
    var locked: String?
    /// The bot's own agent's model list, which names its mode while `locked`.
    var ownModes: AgentModels?

    var body: some View {
        if let locked, compaction != nil || mode != nil || bot?.context?.percent != nil {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    Spacer(minLength: 0)
                    if let compaction {
                        CompactionValue(selection: compaction.wrappedValue, own: bot?.agentCompactSize).fixedSize()
                        Spacer(minLength: 0)
                    }
                    if let percent = bot?.context?.percent {
                        ContextChip(percent: percent)
                    }
                    if let mode { ModeValue(mode: mode.wrappedValue, catalog: ownModes) }
                }
                Text(L10n.tr(locked)).font(.caption).foregroundStyle(Palette.secondary)
            }
        } else if compaction != nil || mode != nil || readOnly || bot?.context?.percent != nil {
            HStack(spacing: 8) {
                Spacer(minLength: 0)
                if let compaction {
                    CompactionPicker(selection: compaction, range: bot?.compactionTokens, own: bot?.agentCompactSize)
                        .fixedSize()
                    Spacer(minLength: 0)
                }
                if let percent = bot?.context?.percent {
                    ContextChip(percent: percent)
                }
                if readOnly {
                    Label(L10n.tr("Read only"), systemImage: "lock")
                        .font(.subheadline)
                        .foregroundStyle(Palette.secondary)
                        .frame(minHeight: 32)
                        .accessibilityElement(children: .ignore)
                        .accessibilityLabel(L10n.tr("Permissions"))
                        .accessibilityValue(L10n.tr("Read only"))
                        .accessibilityIdentifier("plan-permissions")
                } else if let mode {
                    ModeMenu(mode: mode, catalog: catalog)
                }
            }
        }
    }
}


/// The main conversation's agent-reported context use. It is read-only and absent whenever either side is unknown.
private struct ContextChip: View {
    let percent: Int
    var body: some View {
        HStack(spacing: 5) {
            Image(systemName: "chart.bar").font(.caption)
            Text(verbatim: "\(percent)%").lineLimit(1)
        }
        .font(.subheadline)
        .foregroundStyle(Palette.secondary)
        .frame(minHeight: 32)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(L10n.tr("Context"))
        .accessibilityValue("\(percent)%")
    }
}
