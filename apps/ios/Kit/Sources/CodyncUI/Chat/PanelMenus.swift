import CodyncKit
import SwiftUI

/// A model panel's bottom row (the desktop's footer): when the chat is summarized in the middle (`CompactionPicker`)
/// and the permissions at the right end (`ModeMenu`), each where this place can change it. Only the permissions'
/// label gives way on a narrow screen.
struct PanelMenus: View {
    var compaction: Binding<CompactionThreshold>?
    /// The saved bot: its window's sizes and the size its agent compacts at by the user's settings.
    var bot: Bot?
    var mode: Binding<String?>?
    /// The agent's model list; nil while it loads.
    let catalog: AgentModels?

    var body: some View {
        if compaction != nil || mode != nil {
            HStack(spacing: 8) {
                Spacer(minLength: 0)
                if let compaction {
                    CompactionPicker(selection: compaction, range: bot?.compactionTokens, own: bot?.agentCompactSize)
                        .fixedSize()
                    Spacer(minLength: 0)
                }
                if let mode { ModeMenu(mode: mode, catalog: catalog) }
            }
        }
    }
}
