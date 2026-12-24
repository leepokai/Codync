import ActivityKit
import CodyncKit
import SwiftUI
import WidgetKit

/// The bot's Live Activity while this phone is on a call with it: the bot, the call's length and its two buttons
/// (mute, end), which work without opening the app (`MuteCallIntent`, `EndCallIntent`).
@MainActor
struct CallActivityViews {
    let context: ActivityViewContext<BotActivityAttributes>
    let state: BotActivityPresentation

    private var since: Date { context.state.callStartedAt ?? .now }
    private var muted: Bool { context.state.callMuted == true }

    @ViewBuilder func avatar(_ size: CGFloat) -> some View {
        if context.attributes.currentCustomIconName != nil {
            CustomActivityIcon(attributes: context.attributes, size: size)
        } else {
            ActivityAvatar(shape: context.attributes.avatarShape, color: context.attributes.avatarColor, state: state, size: size)
        }
    }

    var timer: some View {
        Text(since, style: .timer)
            .font(.footnote.monospacedDigit())
            .foregroundStyle(Palette.secondary)
            .lineLimit(1)
            .fixedTextSize()
    }

    /// The call's length over the bot's name.
    var title: some View {
        VStack(alignment: .leading, spacing: Space.s2) {
            timer
            Text(context.attributes.name).font(.title3.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1)
        }
        .fixedTextSize()
    }

    /// Mute and end, round.
    var buttons: some View {
        let size: CGFloat = 44
        return HStack(spacing: Space.s10) {
            Button(intent: MuteCallIntent(botId: context.attributes.botId)) {
                Image(systemName: muted ? "mic.slash" : "mic")
                    .font(.system(size: size * 0.42, weight: .medium))
                    .foregroundStyle(muted ? Palette.onAccent : Palette.text)
                    .frame(width: size, height: size)
                    .background(muted ? Palette.accentFill : Palette.fieldStrong, in: Circle())
            }
            .accessibilityLabel(L10n.tr(muted ? "Unmute" : "Mute"))
            Button(intent: EndCallIntent(botId: context.attributes.botId)) {
                Image(systemName: "xmark")
                    .font(.system(size: size * 0.42, weight: .semibold))
                    .foregroundStyle(Palette.onDanger)
                    .frame(width: size, height: size)
                    .background(Palette.dangerFill, in: Circle())
            }
            .accessibilityLabel(L10n.tr("End call"))
        }
        .buttonStyle(.plain)
    }

    /// The island: expanded, the bot and the call's length on one side and the buttons on the other; compact, the
    /// avatar and the length; minimal, the avatar.
    var island: DynamicIsland {
        DynamicIsland {
            DynamicIslandExpandedRegion(.leading) {
                HStack(spacing: Space.s12) {
                    avatar(44)
                    title
                }
                .frame(maxHeight: .infinity)
                .dynamicIsland(verticalPlacement: .belowIfTooWide)
            }
            DynamicIslandExpandedRegion(.trailing) {
                buttons.frame(maxHeight: .infinity)
            }
        } compactLeading: {
            avatar(20)
        } compactTrailing: {
            timer.frame(maxWidth: 44)
        } minimal: {
            avatar(20).accessibilityLabel("\(context.attributes.name), \(L10n.tr(state.title))")
        }
        .keylineTint(state.tint)
        .widgetURL(context.attributes.link ?? AppEnvironment.current.link("computers"))
    }

    /// The Lock Screen and banner card: the bot, the call, its buttons, and what the bot is doing.
    var card: some View {
        VStack(alignment: .leading, spacing: Space.s10) {
            HStack(spacing: Space.s12) {
                avatar(44)
                title
                Spacer(minLength: Space.s8)
                buttons
            }
            Text(context.state.activity.isEmpty ? L10n.tr(state.title) : context.state.activity)
                .font(.footnote)
                .foregroundStyle(Palette.secondary)
                .lineLimit(1)
                .contentTransition(.interpolate)
        }
        .padding(Space.s16)
        .fixedTextSize()
    }
}
