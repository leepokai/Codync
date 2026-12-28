import Foundation

// A bot's fallback chain over the host API (docs/features/agent-fallback.md).

extension HostClient {
    /// The head of the chain again (the bot's own agent, or with `taskId` that thread's): now when idle, otherwise for
    /// its next turn. The host posts the chat line.
    public func switchBack(_ botId: String, taskId: String? = nil) async throws {
        var body = ["botId": botId]
        body["taskId"] = taskId
        let _: Empty = try await call("switchBack", body)
    }

    /// The picked mode that waits for the next turn is put in effect now: the running turn, the bot's chat's or with
    /// `taskId` that thread's, stops and goes on in it.
    public func applyModeNow(_ botId: String, taskId: String? = nil) async throws {
        var body = ["botId": botId]
        body["taskId"] = taskId
        let _: Empty = try await call("applyModeNow", body)
    }

    /// The bot chat's message box pick (`hello.chatModel`): it becomes the bot's own agent, login and model, the one it
    /// ran on moves to the front of its fallbacks, the picked login's rest ends, and an idle bot moves to it now.
    public func setChatModel(botId: String, pick: ThreadPick) async throws -> Bot {
        struct Req: Encodable {
            var botId: String
            var backend: String
            var loginProfile: String?
            var model: ThreadSetup.Model

            func encode(to encoder: any Encoder) throws {
                var c = encoder.container(keyedBy: CodingKeys.self)
                try c.encode(botId, forKey: .botId)
                try c.encode(backend, forKey: .backend)
                // Null for the computer's own login.
                try c.encode(loginProfile, forKey: .loginProfile)
                try c.encode(model, forKey: .model)
            }

            enum CodingKeys: String, CodingKey { case botId, backend, loginProfile, model }
        }
        struct Res: Decodable { var bot: Bot }
        let req = Req(botId: botId, backend: pick.login.backend, loginProfile: pick.login.loginProfile, model: pick.model)
        let res: Res = try await call("setChatModel", req)
        return res.bot
    }

    /// The resend scheduled for when a limit resets (`Resend`) doesn't go.
    public func cancelResend(_ botId: String) async throws {
        let _: Empty = try await call("cancelResend", ["botId": botId])
    }

    /// Whether a message every agent was out of usage for goes out again on its own once one resets (per computer).
    public func setAutoResend(_ enabled: Bool) async throws {
        let _: Empty = try await call("setAutoResend", ["enabled": enabled])
    }
}
