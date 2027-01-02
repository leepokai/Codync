import CodyncKit
import SwiftUI

public extension EnvironmentValues {
    /// Goes to a bot's chat, from whatever page is in front.
    @Entry var openBot: @MainActor (BotReference) -> Void = { _ in }
}

/// The place of the bar of the call under way (`AccountStore.call`), empty without one: floating over a conversation's top, which stays
/// readable and usable under it, and taking its own room on any other page. A sheet has none: the page under it does. `chat`: the
/// bot whose chat the page is.
public struct CallBarSlot: View {
    let chat: BotReference?
    @Environment(AccountStore.self) private var accounts
    @Environment(\.openBot) private var openBot
    @Environment(\.inSheet) private var inSheet
    @Environment(\.standsBehind) private var standsBehind
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    public init(chat: BotReference? = nil) { self.chat = chat }

    public var body: some View {
        ZStack {
            if !inSheet, let call = accounts.call {
                let elsewhere = call.bot != chat
                CallBar(call: call, openChat: elsewhere ? { openBot(call.bot) } : nil) { accounts.endCall() }
                    .environment(call.store)
                    .onChange(of: elsewhere && !standsBehind, initial: true) { _, shows in if shows { call.showsElsewhere() } }
                    .id(call.id)
                    .padding(.vertical, Space.s4)
                    .transition(.move(edge: .top).combined(with: .opacity))
            }
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: accounts.call?.id)
    }
}

/// A call as Grok Bot shows it: a floating bar with the bot, what is heard and said, the call settings, mute and the way out.
private struct CallBar: View {
    let call: Call
    /// Goes to the bot's chat; nil there.
    let openChat: (() -> Void)?
    let close: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var settings = false

    private var session: (any VoiceEngine)? { call.session }
    private var bot: Bot? { call.store.bot(call.bot.botId) }

    var body: some View {
        VStack(spacing: Space.s6) {
            bar
            if let result = session?.searchResult { CallSearchView(result: result) }
            if case .failed(let message, _) = session?.phase {
                line(message, color: Palette.danger)
            } else if session?.phase == .interrupted {
                Button { session?.resume() } label: {
                    line("Audio paused by another app. Tap to resume.", color: Palette.secondary, as: .label)
                        .contentShape(Capsule())
                }
                .buttonStyle(.plain)
            } else if let download = session?.download {
                line(download.line, color: Palette.secondary)
            } else if let notice = call.notice {
                line(notice, color: Palette.secondary)
            }
        }
        .padding(.horizontal, Space.s12)
        .animation(Motion.reduced(Motion.fade, reduceMotion), value: session?.phase)
        .animation(Motion.reduced(Motion.fade, reduceMotion), value: call.notice)
        .animation(Motion.reduced(Motion.fade, reduceMotion), value: session?.download == nil)
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: session?.searchResult?.html)
        .codyncSheet(isPresented: $settings) { VoiceChatSettingsView() }
    }

    private func line(_ text: String, color: Color, as role: GlassRole = .surface) -> some View {
        Text(L10n.tr(text))
            .font(.footnote.monospacedDigit())
            .foregroundStyle(color)
            .multilineTextAlignment(.center)
            .padding(.horizontal, Space.s12)
            .padding(.vertical, Space.s8)
            .glass(in: Capsule(), as: role)
            .transition(.opacity)
    }

    private var bar: some View {
        HStack(spacing: Space.s10) {
            avatar
            LevelDots(level: session?.level ?? 0, speaking: call.isSpeaking,
                      working: bot?.isWorking == true, connecting: session?.phase.isConnecting ?? true,
                      reduceMotion: reduceMotion)
                .frame(maxWidth: .infinity)
                .frame(height: 20)
                .accessibilityLabel(L10n.tr(statusText))
            // Audio leaves the phone: say where.
            if let provider = session?.provider {
                Text(provider.name)
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(Palette.secondary)
                    .accessibilityLabel(L10n.fill(L10n.tr("Voice by {name}"), ["name": provider.name]))
            }
            round("Call settings", "gearshape") { settings = true }
            round(call.isMuted ? "Unmute" : "Mute", call.isMuted ? "mic.slash" : "mic", on: call.isMuted) { call.toggleMute() }
            Button(action: close) {
                Image(systemName: "xmark")
                    .font(.system(size: Self.iconSize, weight: .semibold))
                    .foregroundStyle(Palette.onDanger)
                    .frame(width: Self.buttonSize, height: Self.buttonSize)
                    .background(Palette.dangerFill, in: Circle())
            }
            .buttonStyle(PressScale())
            .accessibilityLabel(L10n.tr("End call"))
            .help(L10n.tr("End call"))
        }
        .padding(.leading, Space.s14)
        .padding(.trailing, Space.s8)
        .padding(.vertical, Space.s8)
        .glass(in: Capsule())
        .shadow(color: Palette.shadow, radius: 16, y: 6)
    }

    /// The bot; tapping it while it talks cuts the reply short, else it goes to its chat.
    private var avatar: some View {
        Button { if call.isSpeaking { call.interrupt() } else { openChat?() } } label: {
            Group {
                if let bot { CharacterAvatar(bot: bot, size: 34) }
            }
            .scaleEffect(call.isSpeaking && !reduceMotion ? 1.1 : 1)
            .animation(reduceMotion ? nil : .easeInOut(duration: 0.6).repeatForever(autoreverses: true), value: call.isSpeaking)
        }
        .buttonStyle(.plain)
        .disabled(!call.isSpeaking && openChat == nil)
        .accessibilityLabel(call.isSpeaking ? L10n.tr("Interrupt") : bot?.name ?? "")
        .accessibilityIdentifier("call-bot")
    }

    private func round(_ label: String, _ symbol: String, on: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: Self.iconSize, weight: .medium))
                .foregroundStyle(on ? Palette.onAccent : Palette.text)
                .contentTransition(.symbolEffect(.replace))
                .frame(width: Self.buttonSize, height: Self.buttonSize)
                .background(on ? Palette.accentFill : Palette.background, in: Circle())
        }
        .buttonStyle(PressScale())
        .accessibilityLabel(L10n.tr(label))
        .help(L10n.tr(label))
    }

    private static let buttonSize: CGFloat = 46
    private static let iconSize: CGFloat = 17

    private var statusText: String {
        switch session?.phase {
        case .starting, nil: "Connecting"
        case .reconnecting: "Reconnecting"
        case .interrupted: "Paused"
        case .speaking: "Speaking"
        case .failed: "Can't listen"
        case .listening where call.isMuted: "Muted"
        case .listening: bot?.isWorking == true ? "Working, listening" : "Listening"
        }
    }
}
