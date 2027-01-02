import SwiftUI

extension View {
    /// `botId`'s chat, or the thread whose thread bot it is, is read while this shows and no drawer is open beside it; nil
    /// (a task no thread took yet) reads nothing.
    func readingConversation(_ botId: String?) -> some View {
        modifier(ReadingConversation(botId: botId))
    }
}

/// A scoped read receipt follows view visibility, rather than roster selection.
private struct ReadingConversation: ViewModifier {
    let botId: String?
    @Environment(BotStore.self) private var model
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.standsAside) private var standsAside
    @State private var token = UUID()
    @State private var visible = false

    func body(content: Content) -> some View {
        content
            .onAppear { visible = true; update() }
            .onDisappear { visible = false; update() }
            .onChange(of: scenePhase) { _, _ in update() }
            .onChange(of: standsAside) { _, _ in update() }
            .onChange(of: botId) { _, _ in update() }
            .onChange(of: model.connection) { _, _ in update() }
    }

    private func update() {
        model.setReading(token, botId: botId ?? "", active: botId != nil && visible && !standsAside && scenePhase == .active)
    }
}
