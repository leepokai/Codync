import SwiftUI
import Testing
import UIKit
@testable import CodyncKit
@testable import CodyncUI

/// The messages show through what floats on glass over a chat, but a tap beside its buttons isn't one on the link that
/// lies there, as on the box over an artifact (`theBoxKeepsItsTouchesOffThePage`). iOS 27's glass keeps such a tap by
/// itself, so only iOS 26 shows a difference.
@MainActor struct FloatingTapsTests {
    enum Floating: CaseIterable {
        case messageBox, commandList, findBar, workCapsule, backgroundCapsule
    }

    @Test(arguments: Floating.allCases) func keepsItsTapsOffTheMessages(_ floating: Floating) {
        let (storage, suite) = context()
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in FakeRemote(.connecting) }
        defer { store.retire() }
        let messages = UIView()
        inPhoneWindow(ViewBehind(view: messages).overlay { view(floating) }.ignoresSafeArea(), on: store) { window in
            let through = stride(from: 40.0, through: 350, by: 5).filter { window.hitTest(CGPoint(x: $0, y: 320), with: nil) === messages }
            #expect(through.isEmpty, "the messages are tapped there")
            #expect(window.hitTest(CGPoint(x: 195, y: 40), with: nil) === messages, "above it")
        }
    }

    @ViewBuilder private func view(_ floating: Floating) -> some View {
        switch floating {
        case .messageBox:
            Composer(botId: "b1", replyingTo: .constant(nil), onCall: {})
        case .commandList:
            // Few enough to need no scroll view.
            CommandList(commands: ["review", "deploy"].map { SlashCommand(name: $0, icon: "bolt", title: $0, detail: "", action: .skill($0)) },
                        agentName: { $0 }, agentRegistry: { $0 }) { _ in }
        case .findBar:
            FindBar(find: .constant(ConversationFind()), matches: [], step: { _ in }, close: {})
        case .workCapsule:
            WorkCapsule(botId: "b1", work: WorkSections([WorkTask(id: "t1", title: "Fix login", status: .working)])) {}
        case .backgroundCapsule:
            BackgroundCapsule(label: (text: "npm test", since: 0))
        }
    }
}
