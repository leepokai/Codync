import CodyncKit
import CodyncUI
import SwiftUI

/// A user-made section's heading in the roster, in `ComputerSection`'s look (name, bot count, a
/// trailing chevron): tap folds its bots away on this device; folded, it shows the highest dot of
/// its bots' chats.
struct RosterSectionHeader: View {
    let section: RosterSection
    /// Whether touch and hold opens its menu (rename, remove): not on a computer without sections.
    let hasMenu: Bool
    let toggle: () -> Void
    var moving = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// The dot it shows: only while its rows, which show their own, are folded away.
    private var shownDot: NotificationDot? { section.folded || moving ? section.dot : nil }

    var body: some View {
        HStack(spacing: Space.s6) {
            // The name gives way first: the count, dot and chevron keep their room.
            Text(section.name)
                .font(.footnote.weight(.semibold))
                .foregroundStyle(Palette.secondary)
                .lineLimit(1)
            Text("\(section.count)")
                .font(.footnote)
                .foregroundStyle(Palette.tertiary)
                .layoutPriority(1)
            Spacer(minLength: Space.s8)
            // Fades however it changes: a message arriving while folded isn't animated by the store.
            ZStack {
                if let shownDot { NotificationDotView(shownDot).transition(.opacity) }
            }
            .animation(Motion.reduced(Motion.fade, reduceMotion), value: shownDot)
            .layoutPriority(1)
            Image(systemName: "chevron.down")
                .font(.caption.weight(.semibold))
                .foregroundStyle(Palette.tertiary)
                .rotationEffect(.degrees((section.folded || moving) ? -90 : 0))
                .accessibilityHidden(true)
        }
        .rosterHeading()
        .onTapGesture(perform: toggle)
        .accessibilityElement(children: .ignore)
        .accessibilityAddTraits([.isHeader, .isButton])
        .accessibilityLabel(spoken)
        .accessibilityValue((section.folded || moving) ? L10n.tr("Collapsed") : L10n.tr("Expanded"))
        .accessibilityHint(hasMenu ? L10n.tr("Double-tap to fold or expand. Touch and hold to rename or remove the section.")
            : L10n.tr("Double-tap to fold or expand."))
        .accessibilityAction(named: (section.folded || moving) ? L10n.tr("Expand") : L10n.tr("Collapse"), toggle)
        .accessibilityAction(.default) { toggle() }
    }

    /// "Work, 2 bots, Unread": what the count and the dot stand for, its phrase translated before the name goes in.
    private var spoken: String {
        let phrase = section.count == 1 ? L10n.tr("{name}, 1 bot") : L10n.tr("{name}, {count} bots")
        // The name goes in last, so one that reads "{count}" stays as the user typed it.
        let counted = phrase.replacingOccurrences(of: "{count}", with: String(section.count))
            .replacingOccurrences(of: "{name}", with: section.name)
        // The dot, said: its rows, which would say it, are folded away.
        return shownDot.map { counted + ", " + L10n.tr($0.label) } ?? counted
    }
}

/// A plain label, "Pinned" or the "Bots" over the bots in no section, set like a section heading's name so the
/// rows line up; it folds nothing and has no menu.
struct RosterLabel: View {
    let title: String

    var body: some View {
        Text(L10n.tr(title))
            .font(.footnote.weight(.semibold))
            .foregroundStyle(Palette.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .rosterHeading()
            .accessibilityAddTraits(.isHeader)
    }
}

private extension View {
    /// A heading's place over the drawer's rows: its words start where their marks do.
    func rosterHeading() -> some View {
        padding(.horizontal, Space.s12)
            .padding(.top, Space.s12)
            .padding(.bottom, Space.s6)
            .contentShape(Rectangle())
    }
}

/// A Group by status heading over the bots in no section, set like a section heading: the group's name and how many
/// bots it has; it folds nothing and doesn't move.
struct RosterStatusLabel: View {
    let group: StatusGroup
    let count: Int

    var body: some View {
        HStack(spacing: Space.s6) {
            Text(L10n.tr(group.title(bots: true)))
                .font(.footnote.weight(.semibold))
                .foregroundStyle(Palette.secondary)
            Text("\(count)")
                .font(.footnote)
                .foregroundStyle(Palette.tertiary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .rosterHeading()
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}
