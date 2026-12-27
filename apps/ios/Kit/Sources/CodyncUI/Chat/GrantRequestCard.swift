import CodyncKit
import SwiftUI

/// The Allow card on this computer for another computer's bot asking to use it (a `remoteGrant` action), or its group
/// asking for a bot here (`groupJoin`): who asks for what ("lead on laptop asks to use this computer: Files, Shell"), what
/// each grant gives, then Allow and Decline. Allowing the first is confirmed with the system action sheet, since it lets
/// that bot read files, run commands or use the screen here; the rest answers at once.
struct GrantRequestCard: View {
    let data: EntryData
    /// The option whose answer is on its way to the computer, if any.
    var answering: String?
    let respond: (String?) -> Void
    @State private var confirming = false

    private var allow: PermissionOption? { data.options?.first { $0.kind == "allow_once" } }
    private var decline: PermissionOption? { data.options?.first { $0.kind == "reject_once" } }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s10) {
            VStack(alignment: .leading, spacing: Space.s6) {
                Text(verbatim: L10n.tr(data.title ?? "")).font(.headline).foregroundStyle(Palette.text)
                    .fixedSize(horizontal: false, vertical: true)
                if let detail = Request.detail(data) {
                    Text(verbatim: detail).font(.subheadline).foregroundStyle(Palette.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            VStack(spacing: Space.s2) {
                if let allow { row(1, "Allow", option: allow) { if data.actionKind == "groupJoin" { respond(allow.optionId) } else { confirming = true } } }
                if let decline { row(2, "Decline", option: decline) { respond(decline.optionId) } }
            }
            .padding(.horizontal, -Space.s8)
        }
        .askingCard()
        .confirmation("Let another computer's bot use this computer?", isPresented: $confirming, message: data.title) {
            [DialogAction("Allow") { if let allow { respond(allow.optionId) } }]
        }
    }

    private func row(_ number: Int, _ title: String, option: PermissionOption, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: Space.s10) {
                RowNumber {
                    if answering == option.optionId { Spinner(size: 12) } else { Text(verbatim: "\(number)") }
                }
                Text(L10n.tr(title)).font(.body).foregroundStyle(Palette.text)
                Spacer(minLength: 0)
            }
            .decisionRow()
        }
        .buttonStyle(RowStyle())
        .disabled(answering != nil)
        .opacity(answering == nil || answering == option.optionId ? 1 : 0.4)
    }
}
