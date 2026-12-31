import CodyncKit
import SwiftUI

/// A chat's composer with its bot's browser above it: only the composer, as it is alone, while that is closed.
struct BrowserCapsuleSlot<Composer: View>: View {
    let id: String
    let name: String
    @ViewBuilder let composer: Composer
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var viewing = false

    var body: some View {
        let open = model.openBrowser(id)
        // One view that stays, for the sheet to outlive the browser it shows.
        VStack(spacing: Space.s6) {
            if let open {
                BrowserCapsule(open: open) { viewing = true }
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            composer
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: open == nil)
        .codyncSheet(isPresented: $viewing) { BrowserView(id: id, name: name) }
    }
}

/// The bot's browser while a chat has it open, directly above the composer: the site it is on, and whether the user has it
/// or is asked for. It opens the live view. A thread's is one of its `ThreadPills`.
struct BrowserCapsule: View {
    let open: BrowserState.Open
    let view: () -> Void

    var body: some View {
        Button(action: view) {
            HStack(spacing: Space.s8) {
                Image(systemName: "globe").font(.footnote).foregroundStyle(Palette.secondary)
                Text("\(L10n.tr("Browser")) · \(open.label)")
                    .font(.subheadline)
                    .foregroundStyle(open.needsYou ? Palette.attention : Palette.text)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(minHeight: 36)
            .padding(.horizontal, Space.s14)
            .contentShape(Capsule())
        }
        .buttonStyle(PressScale())
        .glass(in: Capsule())
        .padding(.horizontal, Space.s16)
        .accessibilityIdentifier("browser-capsule")
    }
}
