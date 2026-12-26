import CodyncKit
import SwiftUI

/// A call's title: what was talked about, as the bot words it once the call ends. Until then the computer calls it
/// "Voice chat".
private func callTitle(_ line: Entry) -> String {
    guard let title = line.data.text, title != "Voice chat" else { return L10n.tr("Voice chat") }
    return title
}

/// A voice call's line in the chat: its title and length; tapping it opens the call.
struct CallLineRow: View {
    let entry: Entry
    let open: () -> Void

    var body: some View {
        let title = callTitle(entry)
        let length = callLength(entry.data.callSeconds)
        Button(action: open) {
            HStack(spacing: Space.s6) {
                Image(systemName: "waveform").foregroundStyle(Palette.secondary)
                Text(title).foregroundStyle(Palette.text)
                Text(length).monospacedDigit().foregroundStyle(Palette.secondary)
                Image(systemName: "chevron.right").font(.caption2).foregroundStyle(Palette.tertiary)
            }
            .font(.footnote)
            .lineLimit(1)
            .padding(.vertical, Space.s6)
            .frame(maxWidth: .infinity)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
        .accessibilityLabel("\(title)\(length)")
        .accessibilityHint(L10n.tr("Opens the call"))
    }
}

/// What a voice call said, oldest first: the user's and the voice's words, and the messages it carried to the bot
/// and back, which the chat itself leaves out.
struct CallConversationView: View {
    let line: Entry
    @Environment(BotStore.self) private var model
    /// The call's own messages, which the chat this device holds may not reach back to; nil while they load.
    @State private var fetched: [Entry]?
    @State private var error: String?

    var body: some View {
        let entry = model.chat(line.botId).first { $0.id == line.id } ?? line
        let messages = model.chat(line.botId).withCallEntries(fetched ?? []).callConversation(entry)
        VStack(spacing: 0) {
            ModalHeader { Text(verbatim: callTitle(entry)) }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    CallHeader(line: entry)
                    Group {
                        if let error {
                            Text(L10n.tr(error)).font(.footnote).foregroundStyle(Palette.danger)
                        } else if fetched == nil, line.data.call != nil {
                            Spinner(size: 14).accessibilityLabel(L10n.tr("Loading the call"))
                        } else if messages.isEmpty {
                            Text(L10n.tr("Nothing was said on this call.")).font(.footnote).foregroundStyle(Palette.tertiary)
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.bottom, Space.s16)
                    ForEach(Array(messages.enumerated()), id: \.offset) { i, message in
                        row(message).padding(.top, i == 0 ? 0 : message.gap(after: messages[i - 1]))
                    }
                }
                .padding(.horizontal, Space.s16)
                .padding(.bottom, Space.s16)
            }
            // A short call reads from the top; a long one opens at its end.
            .defaultScrollAnchor(.top, for: .alignment)
            .defaultScrollAnchor(.bottom, for: .initialOffset)
            .defaultScrollAnchor(.bottom, for: .sizeChanges)
        }
        .background(Palette.background)
        .task(id: line.id) {
            guard let call = line.data.call else { return }
            do {
                fetched = try await model.callEntries(line.botId, call: call)
            } catch {
                fetched = []
                self.error = error.localizedDescription
            }
        }
    }

    @ViewBuilder private func row(_ message: CallMessage) -> some View {
        switch message.speaker {
        case .user:
            Text(message.text)
                .foregroundStyle(Palette.text)
                .padding(.horizontal, Space.s16).padding(.vertical, Space.s10)
                .background(Palette.bubbleUser, in: RoundedRectangle(cornerRadius: Radius.bubble, style: .continuous))
                .frame(maxWidth: .infinity, alignment: .trailing)
                .padding(.leading, Space.s40)
        case .voice:
            Text(message.text)
                .foregroundStyle(Palette.text)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.trailing, Space.s40)
        case .voiceToBot:
            Label(message.text, systemImage: "arrow.turn.down.right")
                .font(.footnote)
                .foregroundStyle(Palette.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
        case .bot:
            MarkdownText(message.text)
                .equatable()
                .textSelection(.enabled)
                .padding(.horizontal, Space.s16).padding(.vertical, Space.s10)
                .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.bubble, style: .continuous))
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.trailing, Space.s40)
        }
    }
}

/// Who the call was with, when it ended and how long it lasted, above what was said.
private struct CallHeader: View {
    let line: Entry
    @Environment(BotStore.self) private var model

    var body: some View {
        VStack(spacing: Space.s4) {
            if let bot = model.bots[line.botId] {
                BotAvatar(bot: bot, members: model.members(of: bot), size: 52, animated: false)
                    .padding(.bottom, Space.s8)
                Text(bot.name).font(.headline).foregroundStyle(Palette.text)
            }
            Text(RelativeTime.separator(Date(milliseconds: line.createdAt)) + callLength(line.data.callSeconds))
                .font(.footnote)
                .monospacedDigit()
                .foregroundStyle(Palette.tertiary)
        }
        .frame(maxWidth: .infinity)
        .padding(.top, Space.s12)
        .padding(.bottom, Space.s24)
        .accessibilityElement(children: .combine)
    }
}

private extension CallMessage {
    /// The space above this message: wide where you start a new exchange, close within one.
    func gap(after previous: CallMessage) -> CGFloat {
        speaker == .user && previous.speaker != .user ? 24 : 8
    }
}

/// A call's length after its title or time: " · 00:16"; empty while it has none.
func callLength(_ seconds: Int?) -> String {
    seconds.map { String(format: " · %02d:%02d", $0 / 60, $0 % 60) } ?? ""
}
