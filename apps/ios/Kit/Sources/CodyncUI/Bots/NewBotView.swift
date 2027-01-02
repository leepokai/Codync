import CodyncKit
import SwiftUI

/// A new bot, profile first (Grok Bot's Create New Bot): its avatar and name. Everything else
/// starts on the usual defaults and is changed afterwards in the bot's Settings.
public struct NewBotView: View {
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var draft = BotDraft()
    @State private var saving = false
    @State private var error: String?
    @FocusState private var naming: Bool
    private let computers: [(id: ComputerID, label: String)]
    @Binding private var computer: ComputerID

    /// `computers` can take the bot; the caller swaps the `BotStore` to match `computer`.
    public init(computers: [(id: ComputerID, label: String)], computer: Binding<ComputerID>) {
        self.computers = computers
        _computer = computer
    }

    public var body: some View {
        VStack(spacing: 0) {
            ModalHeader("New bot") {
                if saving {
                    Spinner()
                } else {
                    IconButton("Create", systemImage: "checkmark", action: save)
                        .disabled(model.connection != .online)
                }
            }
            ScrollView {
                VStack(spacing: Space.s32) {
                    VStack(spacing: Space.s16) {
                        CharacterAvatar(shape: draft.avatarShape, color: draft.avatarColor, size: 96)
                        TextField(L10n.tr("Name your bot"), text: $draft.name)
                            .textFieldStyle(.plain)
                            .font(.title2.weight(.semibold))
                            .foregroundStyle(Palette.text)
                            .multilineTextAlignment(.center)
                            .submitLabel(.done)
                            .focused($naming)
                            .onSubmit(save)
                    }
                    AvatarPicker(shape: $draft.avatarShape, color: $draft.avatarColor)
                    if computers.count > 1 || model.connection != .online { place }
                    if let error {
                        Text(L10n.tr(error))
                            .font(.footnote)
                            .foregroundStyle(Palette.danger)
                            .multilineTextAlignment(.center)
                            .transition(.opacity)
                    }
                }
                .frame(maxWidth: .infinity)
                .padding(.horizontal, Space.s20)
                .padding(.top, Space.s8)
                .padding(.bottom, Space.s24)
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .background(Palette.background)
        .onAppear { naming = true }
    }

    /// The computer the bot is made on, and what keeps it from being made.
    private var place: some View {
        VStack(alignment: .leading, spacing: Space.s6) {
            if computers.count > 1 {
                ValueRow("Computer") {
                    ChoicePicker(selection: $computer, options: computers, verbatim: true)
                        .accessibilityLabel(L10n.tr("Computer"))
                }
            }
            if model.connection != .online {
                Text(L10n.tr(computers.count > 1
                    ? "Connect this computer to create the bot, or choose another computer."
                    : "Connect this computer to create the bot."))
                    .font(.caption).foregroundStyle(Palette.warning)
            }
        }
    }

    private func save() {
        guard !saving, model.connection == .online else { return }
        saving = true
        error = nil
        var draft = draft
        draft.name = draft.name.trimmingCharacters(in: .whitespacesAndNewlines)
        model.fillDefaults(&draft)
        Task {
            do {
                let bot = try await model.save(draft)
                dismiss()
                model.selection = bot.id
            } catch {
                withAnimation(Motion.fade) { self.error = error.localizedDescription }
            }
            saving = false
        }
    }
}

private extension BotStore {
    /// Picks an installed agent we know (a registry agent nobody chose is never the default);
    /// empty cwd requests the bot's own folder from the host. Connectors and skills stay unset:
    /// the host turns on every one it can run.
    func fillDefaults(_ draft: inout BotDraft) {
        if hello?.backends.first(where: { $0.id == draft.backend })?.available != true,
           let first = hello?.backends.first(where: { $0.available && $0.curated == true }) {
            draft.backend = first.id
        }
    }
}
