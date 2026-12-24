import CodyncKit
import SwiftUI

/// A pending folder trust card's answer: Trust / Not now, or a spinner while the host takes it.
struct FolderTrustActions: View {
    let entry: Entry
    @Environment(BotStore.self) private var model

    var body: some View {
        Group {
            if model.answering[entry.id] != nil {
                Spinner(size: 14).transition(.opacity)
            } else {
                WrapLayout(spacing: Space.s10) {
                    Button(L10n.tr("Trust")) { model.answerFolderTrust(entry, trust: true) }
                        .buttonStyle(PrimaryButtonStyle())
                    Button(L10n.tr("Not now")) { model.answerFolderTrust(entry, trust: false) }
                        .buttonStyle(.secondary)
                }
                .transition(.opacity)
            }
        }
    }
}
