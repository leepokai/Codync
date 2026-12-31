import CodyncKit
import SwiftUI

/// Access requests still waiting after their sheet closed: the code to check, until the computer answers.
public struct AccessBanners: View {
    @Environment(AccountStore.self) private var accounts

    public init() {}

    public var body: some View {
        VStack(spacing: Space.s8) {
            ForEach(Array(accounts.pendingAccess.values).sorted { $0.requestId < $1.requestId }) { ticket in
                let computer = accounts.cloudComputers.first { $0.computerId == ticket.computerId }
                let name = computer?.name ?? L10n.tr("Your computer")
                HStack(spacing: Space.s12) {
                    Spinner(size: 16)
                    VStack(alignment: .leading, spacing: Space.s2) {
                        if computer?.cloud != nil {
                            // A cloud computer approves this iPhone by itself: no code to check.
                            Text(L10n.tr("Connecting to \(name)…")).font(.subheadline.weight(.medium)).foregroundStyle(Palette.text)
                        } else {
                            Text(L10n.tr("Approve on \(name)")).font(.subheadline.weight(.medium)).foregroundStyle(Palette.text)
                            Text(verbatim: "\(L10n.tr("Code")) \(ticket.code.prefix(3)) \(ticket.code.suffix(3))")
                                .font(.footnote.monospacedDigit()).foregroundStyle(Palette.secondary)
                        }
                    }
                    Spacer(minLength: Space.s8)
                    IconButton("Cancel request", systemImage: "xmark") {
                        Task { await accounts.cancelAccess(ticket.computerId) }
                    }
                }
                .padding(.leading, Space.s14)
                .padding(.trailing, Space.s6)
                .padding(.vertical, Space.s8)
                .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .padding(.horizontal, Space.s16)
        .padding(.bottom, accounts.pendingAccess.isEmpty ? 0 : Space.s8)
        .animation(Motion.layout, value: accounts.pendingAccess.keys.sorted())
        .accessibilityElement(children: .contain)
    }
}
