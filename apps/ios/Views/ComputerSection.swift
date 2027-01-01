import CodyncKit
import CodyncUI
import SwiftUI

/// A computer's heading above its bots: badge, name and connection (the symbol of its route alone while it is online), and
/// while folded the highest dot of its bots' chats. Tap folds its bots away; touch and hold, then drag, moves the computer (on
/// this device).
struct ComputerSection: View {
    let store: BotStore
    let empty: Bool
    let collapsed: Bool
    /// Its bots' highest dot: shown only while they're folded away, as a folded section's.
    let dot: NotificationDot?
    let toggle: () -> Void
    let move: (ComputerID, Int) -> Void
    /// Reconnect now; nil unless it reads Offline.
    let reconnect: (() -> Void)?
    /// Reconnect was pressed: a spinner stands in its place while that attempt runs.
    @State private var reconnecting = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            heading
            if empty && !collapsed {
                Text(L10n.tr("No bots yet"))
                    .font(.footnote)
                    .foregroundStyle(Palette.tertiary)
                    .padding(.horizontal, Space.s12)
                    .padding(.bottom, Space.s4)
                    .transition(.opacity)
                    .onAppear(perform: store.listedEmpty)
            }
        }
        .padding(.top, Space.s8)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits([.isHeader, .isButton])
        .accessibilityLabel([store.hostName, L10n.tr(store.statusText), shownDot.map { L10n.tr($0.label) }].compactMap(\.self).joined(separator: ", "))
        .accessibilityValue(L10n.tr(collapsed ? "Collapsed" : "Expanded"))
        .accessibilityHint(L10n.tr("Double-tap to fold or expand. Touch and hold, then drag to reorder on this device."))
        .accessibilityAction(named: L10n.tr(collapsed ? "Expand" : "Collapse"), toggle)
        .accessibilityAction(.default) { toggle() }
        .accessibilityActions {
            Button(L10n.tr("Move up")) { move(store.computer.id, -1) }
            Button(L10n.tr("Move down")) { move(store.computer.id, 1) }
            if reconnect != nil { Button(L10n.tr("Reconnect"), action: retry) }
        }
    }

    private var shownDot: NotificationDot? { collapsed ? dot : nil }

    private var heading: some View {
        HStack(spacing: Space.s6) {
            ComputerBadge(store.computer, size: 18)
            // The connection sits at the trailing edge, before the heading's buttons; under the name where both don't fit.
            WordsRow(spacing: Space.s8) {
                Text(store.hostName)
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(Palette.secondary)
                    .lineLimit(1)
            } beside: {
                if let status = store.statusUnlessOnline {
                    Text(L10n.tr(status))
                        .font(.footnote)
                        .foregroundStyle(store.isUnreachable ? Palette.attention : Palette.tertiary)
                        .contentTransition(.opacity)
                }
            }
            if store.connection == .online {
                RouteIcon(route: store.hostRoute, cloud: store.computer.cloud).font(.footnote).foregroundStyle(Palette.tertiary)
            }
            if let shownDot {
                NotificationDotView(shownDot).padding(.leading, Space.s4).transition(.opacity)
            }
            reconnectAction
            // A button of its own, not only the heading's tap: beside Reconnect, a plain tap gesture loses to that
            // button's touch area, which reaches past its frame.
            Button(action: toggle) {
                Image(systemName: "chevron.down")
                    .font(.caption.weight(.semibold))
                    .fixedTextSize()
                    .foregroundStyle(Palette.tertiary)
                    .rotationEffect(.degrees(collapsed ? -90 : 0))
                    .frame(width: 32, height: 40)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
            .accessibilityHidden(true)
        }
        .padding(.leading, Space.s12)
        .padding(.trailing, Space.s2)
        .contentShape(Rectangle())
        // The attempt it asked for ended (online, or offline again).
        .onChange(of: store.connection == .connecting) { _, connecting in if !connecting { reconnecting = false } }
    }

    /// Reconnect pressed (button or accessibility action): its spinner shows while the attempt runs.
    private func retry() {
        reconnecting = true
        reconnect?()
    }

    /// Offline: Reconnect; once pressed, a spinner while that attempt runs, then the button again if it failed.
    @ViewBuilder private var reconnectAction: some View {
        if reconnecting && store.connection == .connecting {
            Spinner()
                .frame(width: 44, height: 40)
                .accessibilityLabel(L10n.tr("Reconnecting…"))
                .transition(.opacity)
        } else if reconnect != nil {
            Button(action: retry) {
                Image(systemName: "arrow.clockwise")
                    .font(.footnote.weight(.semibold))
                    .fixedTextSize()
                    .foregroundStyle(Palette.secondary)
                    .frame(width: 44, height: 40)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
            .accessibilityLabel(L10n.tr("Reconnect"))
            .help(L10n.tr("Reconnect"))
            .transition(.opacity)
        }
    }
}
