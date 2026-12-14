import SwiftUI

/// The code a sign-in with a code (GitHub) asks the user to paste, shown before its page opens.
/// `ConnectorSignInFlow` awaits it; the view that started the sign-in presents it with `signInCodeDialog`.
@MainActor @Observable
final class SignInCodePrompt {
    /// The code on screen.
    private(set) var code: String?
    @ObservationIgnored private var reply: CheckedContinuation<Bool, Never>?

    /// `true` once the user wants the code copied and the page opened.
    func ask(_ code: String) async -> Bool {
        settle(false)
        self.code = code
        return await withCheckedContinuation { reply = $0 }
    }

    func open() {
        settle(true)
    }

    /// Cancel, or the view that showed it going away: answers no (after `open`, nothing is left to answer).
    func dismissed() {
        code = nil
        settle(false)
    }

    /// The dialog closing, after Copy and open or Cancel: each answers for itself.
    func closed() {
        code = nil
    }

    private func settle(_ open: Bool) {
        reply?.resume(returning: open)
        reply = nil
    }
}

extension View {
    /// Shows `prompt`'s code over this view; a view that goes away answers no.
    func signInCodeDialog(_ prompt: SignInCodePrompt) -> some View {
        notice(
            prompt.code ?? "",
            isPresented: Binding(get: { prompt.code != nil }, set: { if !$0 { prompt.closed() } }),
            message: "Paste this code on the sign-in page that opens next.",
            onCancel: prompt.dismissed
        ) {
            [DialogAction("Copy and open") { prompt.open() }]
        }
        .onDisappear { prompt.dismissed() }
    }
}
