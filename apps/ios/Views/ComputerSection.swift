import CodyncKit
import CodyncUI
import SwiftUI

/// A computer's heading above its bots: badge, name and connection, and while folded the highest dot of its bots'
/// chats. Tap folds its bots away; touch and hold, then drag, moves the computer (on this device).
struct ComputerSection: View {
    let store: BotStore
    let empty: Bool
    let collapsed: Bool
    /// Its bots' highest dot: shown only while they're folded away, as a folded section's.
    let dot: NotificationDot?
    let toggle: () -> Void
    let move: (ComputerID, Int) -> Void
    /// This computer's own Marketplace; nil while it can't be reached.
    let marketplace: (() -> Void)?
    /// This computer's workflows; nil while it is offline or the host has no workflows.
    let workflows: (() -> Void)?
    /// Reconnect now; nil unless it reads Offline.
    let reconnect: (() -> Void)?
    /// Reconnect was pressed: a spinner stands in its place while that attempt runs.
    @State private var reconnecting = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s6) {
            heading
            if empty && !collapsed {
                Text(L10n.tr("No bots yet"))
                    .font(.footnote)
                    .foregroundStyle(Palette.tertiary)
                    .padding(.horizontal, Space.s8)
                    .padding(.bottom, Space.s4)
                    .transition(.opacity)
            }
        }
        .padding(.top, Space.s24)
        .padding(.bottom, Space.s2)
        .padding(.horizontal, -Space.s8)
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
            if let workflows { Button(L10n.tr("Workflows"), action: workflows) }
            if let marketplace { Button(L10n.tr("Marketplace"), action: marketplace) }
        }
    }

    private var shownDot: NotificationDot? { collapsed ? dot : nil }

    private var heading: some View {
        HStack(spacing: Space.s4) {
            ComputerBadge(store.computer, size: 20)
            // The connection sits at the trailing edge, before the heading's buttons; under the name where both don't fit.
            WordsRow(spacing: Space.s8) {
                Text(store.hostName)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Palette.secondary)
                    .lineLimit(1)
            } beside: {
                Text(L10n.tr(store.statusText))
                    .font(.subheadline)
                    .foregroundStyle(store.isUnreachable ? Palette.warning : Palette.tertiary)
                    .contentTransition(.opacity)
            }
            if store.connection == .online {
                RouteIcon(route: store.hostRoute, cloud: store.computer.cloud).font(.footnote).foregroundStyle(Palette.tertiary)
            }
            if let shownDot {
                NotificationDotView(shownDot).padding(.leading, Space.s4).transition(.opacity)
            }
            reconnectAction
            // A button of its own, not only the heading's tap: beside the Workflows button, a plain tap gesture loses
            // to that button's touch area, which reaches past its frame, so a tap on the chevron's right half opened Workflows.
            Button(action: toggle) {
                Image(systemName: "chevron.down")
                    .font(.subheadline.weight(.semibold))
                    .fixedTextSize()
                    .foregroundStyle(Palette.tertiary)
                    .rotationEffect(.degrees(collapsed ? -90 : 0))
                    .frame(width: 40, height: 40)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
            .accessibilityHidden(true)
            if let workflows {
                Button(action: workflows) {
                    Image("workflow")
                        .resizable()
                        .frame(width: 17, height: 17)
                        .foregroundStyle(Palette.secondary)
                        .frame(width: 44, height: 40)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(L10n.tr("Workflows"))
                .help(L10n.tr("Workflows"))
            }
            if let marketplace {
                // After the chevron, as on the desktop; the glyph is light like it, the target finger-sized.
                Button(action: marketplace) {
                    Image(systemName: "puzzlepiece.extension")
                        .font(.subheadline.weight(.semibold))
                        .fixedTextSize()
                        .foregroundStyle(Palette.secondary)
                        .frame(width: 44, height: 40)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(L10n.tr("Marketplace"))
                .help(L10n.tr("Marketplace"))
            }
        }
        .padding(.vertical, Space.s4)
        .padding(.horizontal, Space.s8)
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
                    .font(.subheadline.weight(.semibold))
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
