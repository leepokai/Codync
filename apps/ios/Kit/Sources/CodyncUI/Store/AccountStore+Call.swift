import CodyncKit

extension AccountStore {
    /// Calls a bot, also over another call, which ends first. `makeEngine`: what carries its audio in place of the call settings' own.
    func startCall(_ bot: BotReference, makeEngine: ((VoiceProvider?) -> any VoiceEngine)? = nil) {
        guard call?.bot != bot, let store = stores[bot.computerId] else { return }
        endCall()
        Motion.animate { call = Call(bot, on: store, makeEngine: makeEngine) { [weak self] in self?.endCall() } }
    }

    func endCall() {
        guard let call else { return }
        call.end()
        Motion.animate { self.call = nil }
    }
}
