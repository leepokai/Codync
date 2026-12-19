import CodyncKit
import SwiftUI

/// A model panel's bottom row (the desktop's footer): when the chat is summarized in the middle (`CompactionPicker`)
/// and the permissions at the right end (`ModeMenu`), each where this place can change it; a plan thread's permissions
/// read Read only, not a choice. Only the permissions' label gives way on a narrow screen. While a fallback runs they
/// are the bot's own settings, shown as they are (`locked`), with where they change under them.
struct PanelMenus: View {
    var compaction: Binding<CompactionThreshold>?
    /// The saved bot: its window's sizes, the size its agent compacts at by the user's settings, and its cache switches.
    var bot: Bot?
    /// The bot's own settings, where this place changes its cache switches (`CacheSwitch`) in the summarizing menu.
    var botSettings: Binding<BotDraft>?
    /// The bot's agent's name, for what *Compact while idle* runs.
    var agent = ""
    var mode: Binding<String?>?
    /// A plan thread's: Read only in the menu's place.
    var readOnly = false
    /// The agent's model list; nil while it loads.
    let catalog: AgentModels?
    /// Shown, not chosen here (a fallback runs): where they change.
    var locked: String?
    /// The list that names the mode while `locked`: the bot's own agent's.
    var ownModes: AgentModels?

    var body: some View {
        if let locked, compaction != nil || mode != nil {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    Spacer(minLength: 0)
                    if let compaction {
                        CompactionValue(selection: compaction.wrappedValue, own: bot?.agentCompactSize).fixedSize()
                        Spacer(minLength: 0)
                    }
                    if let mode { ModeValue(mode: mode.wrappedValue, catalog: ownModes) }
                }
                Text(L10n.tr(locked)).font(.caption).foregroundStyle(Palette.secondary)
            }
        } else if compaction != nil || switches || mode != nil || readOnly {
            HStack(spacing: 8) {
                Spacer(minLength: 0)
                if compaction != nil || switches {
                    CompactionPicker(selection: compaction, range: bot?.compactionTokens, own: bot?.agentCompactSize,
                                     settings: botSettings, bot: bot, agent: agent)
                        .fixedSize()
                    Spacer(minLength: 0)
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

    /// Whether the bot has cache switches this place changes: the summarizing menu shows for them alone too. Not while a
    /// fallback runs (`locked`): they're the bot's own settings, changed in Settings.
    private var switches: Bool { Self.showsSwitches(locked: locked, botSettings: botSettings, bot: bot) }

    static func showsSwitches(locked: String?, botSettings: Binding<BotDraft>?, bot: Bot?) -> Bool {
        guard locked == nil, let botSettings, let bot else { return false }
        return !botSettings.wrappedValue.cacheSwitches(of: bot).isEmpty
    }
}
