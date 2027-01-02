import CodyncKit
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

/// The message box under a chat: send, or stop while the bot (or the group) is working
/// there. A leading `/` lists commands (a group's: its bots' skills), a `/` after a space mid-text the skills, each command
/// then standing on a capsule where it acts; in a group, typing `@` lists its bots. Under a task's thread (`workThread`) it takes text, its
/// skills and agent commands (not `/side`, `/new` or `/plan`), and files where the computer takes them: no dictation or call. A new thread's (`start`) takes text only.
struct Composer: View {
    let botId: String
    /// The message the next send quotes, shown above the field until sent or cancelled.
    @Binding var replyingTo: ReplyQuote?
    /// The user's messages waiting behind the bot's work, shown above the box (`QueuedMessages`).
    var queued: [Entry] = []
    /// Starts a voice call; while the box is empty it takes the send button's place.
    var onCall: (() -> Void)?
    /// Interrupts the bot while it is speaking in a voice call.
    var onInterrupt: (() -> Void)?
    /// Over an artifact's page: every message is about the artifact, and the box folds into a button.
    var about: ArtifactBox?
    /// Under a task's thread: Stop while it runs, which asks before it stops the thread.
    var stopThread: (() -> Void)?
    /// A new thread's box: its own draft and its send.
    var start: ComposerStart?
    /// What stays free under it.
    var bottom = Space.s16
    @Environment(BotStore.self) private var model
    @Environment(\.workThread) private var thread
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The field owns its text; the store only keeps a copy. A field bound straight to the
    /// store loses a hardware keyboard's IME composition (Zhuyin, Pinyin, Kana) on iPad.
    @State private var input = ComposerText()
    /// Programmatic edits must discard indices into the previous string. Keyboard edits
    /// bind directly to `input.text` so SwiftUI can maintain selection and IME composition.
    /// The draft is the text that is sent, its commands' `/<name>` words drawn as capsules (`commandCapsules`).
    private var draft: String {
        get { input.text }
        nonmutating set { input.replace(with: newValue) }
    }
    /// Counts the recalls into this box: each flashes its outline (`RecallFlash`).
    @State private var recallFlash = 0
    @State private var pickingFiles = false
    @State private var pickingPhotos = false
    @State private var photoItems: [PhotosPickerItem] = []
    /// The camera card (+ → Camera) in the field's place.
    @State private var camera = false
    @FocusState private var focused: Bool
    @State private var dictation = Dictation()
    @State private var calls = CallGuard()
    /// A new thread is on its way; also with the box gone, when it is to be found on the Threads tab.
    @State private var starting = false
    /// Why a Plan item just chosen opens no plan thread here (the bot's `planUnavailable`), shown as a notice.
    @State private var planHeldBack: String?
    @Namespace private var ownGlass

    private var bot: Bot? { model.bot(botId) }
    private var artifact: Artifact? { about?.artifact }
    private var draftKey: String { start?.draftKey ?? thread?.draftKey ?? artifact.map(BotStore.artifactDraftKey) ?? botId }
    /// Files going out with the next message, kept with the draft.
    private var files: [OutgoingFile] { model.composerFiles(for: draftKey) }
    /// The task a thread's box writes to.
    private var threadTask: WorkTask? { thread.flatMap { thread in bot?.work.first { $0.id == thread.taskId } } }
    /// The turn its Stop is for: the chat's own, or the thread's task while it runs.
    private var working: Bool { start != nil ? false : thread == nil ? bot?.isWorking(in: botId) == true : threadTask?.status.isLive == true }

    private var isEmpty: Bool { draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && files.isEmpty }

    /// The words still being said or transcribed go too, whatever the box holds already.
    private var canSend: Bool {
        let wordsToCome = dictation.phase == .listening || dictation.phase == .transcribing
        return takesMessages && (!isEmpty || wordsToCome)
    }

    /// The computer, or what holds messages for it, takes one now.
    private var takesMessages: Bool {
        if let start { return start.ready && !starting && model.connection == .online }
        // A thread's message has no mailbox to wait in.
        if thread != nil { return !model.isOffline }
        // Offline computers still take text: the relay holds it for them, or with no relay this phone does.
        return model.connection == .online || ((model.canQueue || model.holdsOnPhone) && files.isEmpty)
    }

    /// A bot's or a group's own chat, the only one with calls: not a thread's box, a new thread's or an artifact's.
    private var isChat: Bool { thread == nil && start == nil && artifact == nil }

    /// A bot's own chat (not a group's, a thread's or an artifact's) on a computer that opens plan threads.
    private var opensPlans: Bool { isChat && bot?.isGroup == false && model.startsPlans }

    /// A thread takes files only where its host says so (`talkFiles`).
    private var canAttach: Bool {
        guard start == nil, bot != nil else { return false }
        guard thread != nil else { return true }
        return threadTask?.talkFiles == true
    }

    /// Where the field's own Paste puts images: the attachments, where the box takes files.
    private var pasteTarget: (([NSItemProvider]) -> Void)? {
        guard canAttach else { return nil }
        return { attachPasted($0, from: .field) }
    }

    private var placeholder: String {
        let name = bot?.name ?? ""
        if start != nil { return L10n.tr("What should it work on?") }
        if thread != nil { return L10n.tr("Message this thread") }
        if let artifact { return Self.placeholder(about: artifact) }
        if replyingTo != nil { return L10n.tr("Reply…") }
        if bot?.isGroup == true { return L10n.tr("Message · @ to pick") }
        let key = working ? "Queue a message for {name}" : "Ask {name}"
        return L10n.tr(key).replacingOccurrences(of: "{name}", with: name)
    }

    static func placeholder(about artifact: Artifact) -> String {
        L10n.tr("Message about “{title}”").replacingOccurrences(of: "{title}", with: artifact.title)
    }

    /// The group's bots whose name holds the `@partial` at the end of the draft.
    private var suggestions: [Bot] {
        guard start == nil, bot?.isGroup == true, let query = mentionQuery(draft, members: members) else { return [] }
        return members.filter { query.isEmpty || $0.name.localizedCaseInsensitiveContains(query) }
    }

    /// A group's bots, which its commands act on.
    private var members: [Bot] { bot.map(model.members(of:)) ?? [] }

    /// The commands a capsule may stand for: the bot's chat's whole `/` list, or in a thread its skills and agent commands.
    private var capsuleCommands: [SlashCommand] {
        guard start == nil, bot?.ownedBy == nil else { return [] }
        return SlashCommands.all(for: botId, in: model, inThread: thread != nil)
    }

    /// The `/partial` at the caret, in a bot's or group's own box or a thread's.
    private var slash: SlashTrigger? { start == nil ? input.slashTrigger : nil }

    /// The bot's `/` commands while the draft is `/partial`; mid-text, its skills.
    private var commands: [SlashCommand] {
        // A group on another computer runs that one's commands, which it takes from nobody else.
        guard let slash, bot?.ownedBy == nil else { return [] }
        return SlashCommands.list(for: bot, members: members, query: slash.query, place: slash.place, skills: model.installedSkills,
                                   plans: model.startsPlans, inThread: thread != nil)
    }

    var body: some View {
        BoxUnderLists {
            if !queued.isEmpty {
                QueuedMessages(entries: queued)
                    .padding(.horizontal, Space.s16)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            if !commands.isEmpty {
                CommandList(commands: commands, agentName: model.backendName, agentRegistry: model.agentRegistry, pick: run)
                    .padding(.horizontal, Space.s16)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            if !suggestions.isEmpty {
                MentionList(members: suggestions, pick: mention)
                    .padding(.horizontal, Space.s16)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            if camera {
                CameraCard(attach: { append([$0]) == 1 }, close: { showCamera(false) })
                    .padding(.horizontal, Space.s16)
                    .padding(.top, Space.s6)
                    .padding(.bottom, bottom)
                    .transition(.scale(scale: 0.6, anchor: .bottomLeading).combined(with: .opacity))
            } else {
                field.transition(.opacity)
            }
        }
        .environment(\.boxOpening, opening)
        .holdsBox(pickingFiles || pickingPhotos || dictation.needsKey, opening)
        // Here, not on the box: the camera card takes its place.
        .onChange(of: focused) { follow() }
        .onChange(of: opening.isHeld) { if !opening.isHeld { comeBack() } }
        .onChange(of: opening.isOpen || !draft.isEmpty, initial: true) { _, shows in
            if opening.showsChoices != shows { change { opening.showsChoices = shows } }
        }
        // Another chat's box never opens on this one's camera.
        .onChange(of: draftKey) { if camera { camera = false } }
        .animation(Motion.layout, value: suggestions.map(\.id))
        .animation(Motion.layout, value: commands.map(\.id))
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: queued.isEmpty)
    }

    private var buttonSize: CGFloat { ComposerRow.button }

    /// Where the words belong now. An artifact's box was opened to write in.
    private var wantedShape: ComposerShape {
        // The dictation bar takes the whole row, with words over it once there are any.
        if dictation.busy { return draft.isEmpty ? .unseen : .over }
        return opening.isOpen || about != nil ? .over : .beside
    }

    /// Nobody writes in it: one row, whatever it holds.
    private var rests: Bool { !opening.isOpen && about == nil && !dictation.busy }

    private var opening: BoxOpening { start?.opening ?? ownOpening }

    /// What a send from here runs on, for who can't see that at rest.
    private var modelName: String? {
        if let start { return start.modelName }
        guard let bot, !bot.isGroup else { return nil }
        guard thread != nil else { return dictates ? model.chipName(bot.chatPick) : nil }
        guard model.switchesThreadModels, let threadTask else { return nil }
        return model.chipName(ThreadPick(threadTask, agent: threadTask.agent(of: bot) ?? bot.backend))
    }

    /// The fallback it runs on: a thread's, or the bot's own chat's.
    private var fallbackRun: FallbackRun? {
        if start != nil || artifact != nil { return nil }
        return thread == nil ? bot?.fallbackRun : model.switchesThreadModels ? threadTask?.fallbackRun : nil
    }

    /// It opens and folds as it takes and leaves the keyboard, but keeps its rows behind what was opened from it.
    private func follow() {
        guard !opening.isHeld, opening.isOpen != focused else { return }
        change { opening.isOpen = focused }
    }

    /// What was opened from it is closed: on with the writing it came from, where the page still shows.
    private func comeBack() {
        guard opening.isOpen, !standsBehind else { return follow() }
        if !focused { focused = true }
        Task {
            try? await Task.sleep(for: .milliseconds(600))
            Analytics.shared.capture(.messageBoxReturned(writing: focused))
            follow()
        }
    }

    /// Moves the box's parts; with Reduce Motion they are in their places at once and fade in.
    private func change(_ parts: () -> Void) {
        guard reduceMotion else { return withAnimation(Motion.layout, parts) }
        ink = 0
        parts()
        withAnimation(Motion.fade) { ink = 1 }
    }

    private var outline: RoundedRectangle {
        RoundedRectangle(cornerRadius: shape == .over ? Radius.xl : ComposerRow.height / 2, style: .continuous)
    }

    private var field: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let replyingTo {
                quoteBar(replyingTo).transition(.move(edge: .bottom).combined(with: .opacity))
            }
            if !files.isEmpty {
                fileChips.transition(.move(edge: .bottom).combined(with: .opacity))
            }
            box
        }
        .glass(in: outline)
        .glassEffectID(about.map { _ in ArtifactBox.glassID }, in: about?.glass ?? ownGlass)
        .overlay { RecallFlash(count: recallFlash, shape: outline) }
        // Lines, not the text: an animated transaction on every keystroke breaks IME composition.
        .animation(Motion.layout, value: draft.count(where: \.isNewline))
        .animation(Motion.layout, value: files.map(\.id))
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: replyingTo?.id)
        .dropDestination(for: PickedFile.self) { picked, _ in
            guard canAttach else { return false }
            append(picked.map(\.file))
            return true
        }
        .fileImporter(isPresented: $pickingFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            if case .success(let urls) = result { add(urls) }
        }
        .closesBehind($pickingFiles)
            .quietPresentation(shown: pickingPhotos) {
                $0.photosPicker(isPresented: $pickingPhotos, selection: $photoItems, maxSelectionCount: 10, matching: .images)
            }
            .closesBehind($pickingPhotos)
            .onChange(of: photoItems) { _, items in
                guard !items.isEmpty else { return }
                photoItems = []
                Task { await addPhotos(items) }
            }
        .padding(.horizontal, Space.s16)
        .padding(.top, Space.s6)
        .padding(.bottom, bottom)
    }

    private var trailing: ComposerButton {
        // Beside the dictation bar it sends, and never stops the bot.
        if dictation.busy { return .send }
        if onInterrupt != nil, draft.isEmpty, files.isEmpty { return .interrupt }
        if working, draft.isEmpty, files.isEmpty { return .stop }
        if onCall != nil, draft.isEmpty, files.isEmpty { return .call }
        return .send
    }

    /// One button that morphs between call, send, stop and interrupt: its symbol replaces itself,
    /// its fill crossfades and the capsule narrows to a circle, so switching never pops.
    private var trailingButton: some View {
        let state = trailing
        let enabled = state != .send || canSend
        let (symbol, label, size): (String, String, CGFloat) = switch state {
        case .interrupt: ("stop.fill", "Interrupt", 12)
        case .stop: ("stop.fill", "Stop", 12)
        case .call: ("waveform", "Call", 15)
        case .send: ("arrow.up", "Send", 14)
        }
        let fill: Color = switch state {
        case .interrupt: Palette.dangerFill
        case .send: canSend ? Palette.accentFill : Palette.accentDim
        case .stop, .call: Palette.accentFill
        }
        let ink: Color = switch state {
        case .interrupt: Palette.onDanger
        case .send: canSend ? Palette.onAccent : Palette.tertiary
        case .stop, .call: Palette.onAccent
        }
        return Button {
            switch state {
            case .interrupt: onInterrupt?()
            case .stop: if thread == nil { model.stop(botId) } else { stopThread?() }
            case .call:
                guard calls.startsCall() else { return }
                // The call takes the microphone.
                dictation.stop()
                onCall?()
            case .send: submit()
            }
        } label: {
            Image(systemName: symbol)
                .font(.system(size: size, weight: .bold))
                .contentTransition(.symbolEffect(.replace))
                .foregroundStyle(ink)
                .frame(width: state == .call ? ComposerRow.call : buttonSize, height: buttonSize)
                .background(fill, in: Capsule())
                .contentShape(Capsule())
        }
        .guarded(by: calls)
        .onChange(of: state, initial: true) { calls.shows(state) }
        .disabled(!enabled)
        .keyboardShortcut(state == .send ? KeyboardShortcut(.return, modifiers: .command) : nil)
        .accessibilityLabel(L10n.tr(label))
        .help(L10n.tr(label))
        .animation(Motion.reduced(Motion.morph, reduceMotion), value: state)
        .animation(Motion.reduced(Motion.morph, reduceMotion), value: canSend)
    }

    /// Dictation, beside send / call (Grok Bot's): a light circle with its engine menu.
    private var micButton: some View {
        HStack(spacing: 0) {
            Button {
                Task {
                    await dictation.start(after: draft, model: model) { change in draft = change(draft) }
                }
            } label: {
                Image(systemName: "mic")
                    .font(.system(size: 15, weight: .medium))
                    .foregroundStyle(Palette.secondary)
                    .frame(width: buttonSize, height: buttonSize)
                    .contentShape(Circle())
            }
            .buttonStyle(PressScale())
            .accessibilityLabel(L10n.tr("Dictate"))
            .help(L10n.tr("Dictate"))
            DictationEngineMenu(height: buttonSize)
                .frame(width: shape == .over ? nil : 0, alignment: .leading)
                .waits(shape != .over)
        }
        // The mic and its engine menu share one light capsule.
        .background(Palette.bubbleAgent, in: Capsule())
    }

    /// Where the words stand. Its change animates everything the box moves, not only what's in it: the box grows from its
    /// end, so its row would jump up with it and slide back down.
    @State private var shape = ComposerShape.beside
    /// Whether it is written in, and what was opened from it; a new thread's page has it from there.
    @State private var ownOpening = BoxOpening()
    /// How much of the box shows, on its way in with Reduce Motion.
    @State private var ink = 1.0
    @Environment(\.standsBehind) private var standsBehind

    /// The keyboard comes with an artifact's box opened by its button, and with a new thread's asked for by name.
    private var takesKeyboard: Bool { about?.takesKeyboard == true || start?.takesKeyboard == true }

    /// The words and the row of buttons: the + for files, what the bot runs on, the mic and send / stop / call, or while it
    /// dictates the dictation bar and send.
    private var box: some View {
        ComposerRows(shape: shape, beside: besideWords) {
            focused = true
        } words: {
            words
        } buttons: {
            buttonRow
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: dictation.phase)
        .onChange(of: wantedShape) { _, wanted in
            change { shape = wanted }
        }
        .opacity(ink)
        .codyncSheet(isPresented: $dictation.needsKey) { VoiceChatSettingsView() }
        .notice("Couldn't dictate", isPresented: Binding(get: { dictation.failure != nil }, set: { if !$0 { dictation.failure = nil } }),
                message: dictation.failure)
        .notice("Plan", isPresented: Binding(get: { planHeldBack != nil }, set: { if !$0 { planHeldBack = nil } }),
                message: planHeldBack)
        .onChange(of: draftKey, initial: true) {
            dictation.stop()
            draft = model.composerDraft(for: draftKey)
            // Another draft's box is there at once, as its words are.
            shape = wantedShape
        }
        .onChange(of: input.text) { old, new in
            let place = input.edited(from: old, commands: capsuleCommands)
            // Saved in the same step, as the box is now. Saved as `new`, a capsule's rest (`/pd`) came back into the box
            // from the store, which took the empty box in turn, and so on until SwiftUI stopped them.
            model.setComposerDraft(draft, for: draftKey)
            if let place { capsuleTaken(place, deleted: old.count - new.count > 1 ? .several : .one, rest: new) }
        }
        .onChange(of: takesKeyboard, initial: true) {
            guard takesKeyboard else { return }
            focused = true
            start?.takesKeyboard = false
        }
        // Another chat in the same view never inherits the reply.
        .onChange(of: botId) { replyingTo = nil }
        .onChange(of: replyingTo?.id) { if replyingTo != nil { focused = true } }
        .onDisappear { dictation.stop() }
        // A queued message brought back here: its quote returns, and the box's outline flashes once.
        .onChange(of: model.lastRecall) { _, recall in
            guard let recall, recall.draftKey == draftKey else { return }
            if let reply = recall.reply, isChat { replyingTo = reply }
            focused = true
            recallFlash += 1
        }
        // A draft put back from elsewhere (a rewind's message) shows in the box.
        .onChange(of: model.composerDraft(for: draftKey)) { _, saved in if saved != draft { draft = saved } }
        // Starting a command (a `/` that opens the list): list the computer's skills again.
        .onChange(of: slash?.query.isEmpty == true) { _, opened in
            if opened { Task { await model.refreshPlugins() } }
        }
    }

    private var words: some View {
        HStack(alignment: .top, spacing: 0) {
            TextField(placeholder, text: $input.text, selection: $input.selection, prompt: prompt, axis: .vertical)
                .lineLimit(rests ? 1...1 : 1...8)
                .font(.body)
                .textFieldStyle(.plain)
                .focused($focused)
                // An artifact's page is read once the message about it is written, and a new thread's has nothing to read.
                .keepsKeyboard(about == nil && start == nil)
                .environment(\.layoutDirection, ReadingDirection.of(input.text))
                // The field's own Paste (edit menu, ⌘V) attaches copied images, as + → Paste does.
                .pastesImages(pasteTarget)
                // Each command it names stands on a capsule where it acts (a skill anywhere).
                .commandCapsules(capsuleCommands, later: true, text: input.text, agentRegistry: model.agentRegistry)
                .keepsCaretInView()
                .modifier(ModelAction(name: rests ? modelName : nil) { opening.askModel(by: .action) })
                // A hardware keyboard's Return (⌘↩ too) submits the field and ends editing.
                .onSubmit(newline)
                .padding(.horizontal, Space.s10)
                .padding(.vertical, ComposerRow.over)
                // Out of sight, and still what a tap, VoiceOver and a keyboard find: at 0 it would be gone for them.
                .opacity(rests ? 0.02 : 1)
                .overlay { if rests { restingWords } }
            if let about { foldButton(about) }
        }
    }

    /// Over an artifact's page the system's faint placeholder doesn't read.
    private var prompt: Text? { about.map { _ in Text(placeholder).foregroundStyle(Palette.secondary) } }

    /// What the field holds, as one line cut at its end, which a field can't draw; or in the middle what the box is for.
    private var restingWords: some View {
        Group {
            if draft.isEmpty {
                Text(placeholder).foregroundStyle(Palette.tertiary)
            } else {
                Text(draft.split(whereSeparator: \.isNewline).joined(separator: " "))
                    .foregroundStyle(Palette.text)
                    .environment(\.layoutDirection, ReadingDirection.of(draft))
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .font(.body)
        .lineLimit(1)
        .padding(.horizontal, Space.s10)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private var buttonRow: some View {
        HStack(spacing: Space.s8) {
            if dictation.busy {
                DictationBar(dictation: dictation, height: buttonSize).transition(.opacity)
            } else {
                controls.transition(.opacity)
            }
            if starting {
                Spinner().frame(width: buttonSize, height: buttonSize)
            } else {
                trailingButton
                    // Whichever shows, the call button's room is kept, so what lies beside it never moves under a finger.
                    .frame(minWidth: isChat && !dictation.busy ? ComposerRow.call : nil, alignment: .trailing)
                    .layoutPriority(1)
                    .animation(Motion.layout, value: isEmpty)
            }
        }
    }

    /// A chat's box and an artifact's take dictation.
    private var dictates: Bool { thread == nil && start == nil }

    /// What the buttons beside the words take of the one row: the +, and the mic with the button that ends the row.
    private var besideWords: (leading: CGFloat, trailing: CGFloat) {
        let end = isChat ? ComposerRow.call : buttonSize
        let mark = rests && fallbackRun != nil ? buttonSize + Space.s8 : 0
        return (canAttach ? buttonSize : 0, (dictates ? buttonSize + Space.s8 + end : end) + mark)
    }

    /// The row beside the button that ends it: the + for files, what the bot runs on, and the mic.
    @ViewBuilder private var controls: some View {
        if canAttach { addButton }
        Spacer(minLength: 0)
        Group {
            // A bot's own chat: a group's bots each run on their own; a thread, on its task's agent, fixed.
            if dictates, let bot, !bot.isGroup { ModelChip(bot: bot) }
            if let bot, let threadTask { ThreadComposerChips(bot: bot, task: threadTask) }
            if let start { start.modelButton.disabled(starting) }
        }
        .waits(shape != .over)
        if rests, let fallbackRun { FallbackMark(run: fallbackRun) { opening.askModel(by: .fallback) }.transition(.opacity) }
        if dictates { micButton.layoutPriority(1) }
    }

    /// Reports a capsule Backspace took out whole, once the update is over: `rest` is the box's text as the key alone left it.
    private func capsuleTaken(_ place: AnalyticsEvent.ChipPlace, deleted: AnalyticsEvent.ChipDeletion, rest: String) {
        let key = draftKey
        Task {
            let cameBack = [draft, model.composerDraft(for: key)].contains(rest)
            Analytics.shared.capture(.skillChipRemoved(place, deleted, cameBack ? .cameBack : .gone))
        }
    }

    /// Folds the box over an artifact's page away, once the words still on their way are in it.
    private func foldButton(_ about: ArtifactBox) -> some View {
        Button {
            dictation.finishToFold {
                // The store's copy follows the box a view update late, and the box is gone by then.
                model.setComposerDraft(draft, for: draftKey)
                about.fold(.button)
            }
        } label: {
            Image(systemName: "chevron.down")
                .font(.system(size: 15, weight: .medium))
                .foregroundStyle(Palette.secondary)
                .frame(width: buttonSize, height: buttonSize)
                .contentShape(Circle())
        }
        .buttonStyle(.borderless)
        .accessibilityLabel(L10n.tr("Collapse"))
        .help(L10n.tr("Collapse"))
    }

    /// The quoted message, one line, with a way to drop the reply.
    private func quoteBar(_ target: ReplyQuote) -> some View {
        HStack(spacing: Space.s4) {
            QuoteLine(text: target.text)
            Spacer(minLength: 0)
            IconButton("Cancel reply", systemImage: "xmark") { replyingTo = nil }
        }
        .padding(.leading, Space.s16)
        .padding(.trailing, Space.s6)
        .padding(.top, Space.s6)
    }

    /// The camera, photos, files or the clipboard, from a system menu; dropping files on the box works too. In a bot's own chat on a
    /// computer that has plan threads, then Plan, which fills in `/plan `; where the chat opens none (`planUnavailable`)
    /// it says so under its title, and says why when chosen (a system menu item can't be dimmed and still chosen).
    @ViewBuilder private var addButton: some View {
            DropdownMenu {
                var items = [MenuItem("Camera", icon: "camera") { showCamera(true) },
                             MenuItem("Photos", icon: "photo.on.rectangle") { pickingPhotos = true },
                             MenuItem("Files", icon: "folder") { pickingFiles = true }]
                if UIPasteboard.general.hasImages || UIPasteboard.general.hasURLs {
                    items.append(MenuItem("Paste", icon: "doc.on.clipboard") {
                        attachPasted(UIPasteboard.general.itemProviders, from: .menu)
                    })
                }
                if opensPlans {
                    // What was typed already becomes the topic.
                    items.append(MenuItem("Plan", icon: SlashCommands.plan.icon,
                                          detail: bot?.planUnavailable.map { _ in L10n.tr(PlanUnavailable.itemDetail) }) {
                        guard !holdsBackPlan(at: .menu) else { return }
                        if !draft.hasPrefix("/plan ") { draft = "/plan " + draft }
                        focused = true
                    })
                }
                return items
            } label: { addLabel }
                .accessibilityLabel(L10n.tr("Add files"))
    }

    /// The camera card grows out of the + and shrinks back into it; the keyboard and dictation make way for it.
    private func showCamera(_ shown: Bool) {
        if shown {
            focused = false
            dictation.stop()
        }
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { camera = shown }
    }

    /// A light circle, as the mic's capsule.
    private var addLabel: some View {
        Image(systemName: "plus")
            .font(.system(size: 16, weight: .medium))
            .foregroundStyle(Palette.text)
            .frame(width: buttonSize, height: buttonSize)
            .background(Palette.bubbleAgent, in: Circle())
            .contentShape(Circle())
    }

    private var fileChips: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.s6) {
                ForEach(files) { file in
                    ComposerAttachment(file: file) {
                        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) {
                            model.removeComposerFile(file.id, for: draftKey)
                        }
                    }
                }
            }
            .padding(.horizontal, Space.s10)
            .padding(.top, Space.s8)
        }
    }

    private func add(_ urls: [URL]) {
        append(urls.compactMap { url in
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            return (try? Data(contentsOf: url, options: .mappedIfSafe)).map { OutgoingFile.prepared(name: url.lastPathComponent, data: $0) }
        })
    }

    /// Adds what fits; returns how many were added.
    @discardableResult private func append(_ new: [OutgoingFile]) -> Int {
        guard canAttach else { return 0 }
        var added: [OutgoingFile] = []
        for file in new {
            guard file.data.count <= OutgoingFile.maxSize else {
                model.lastError = "\(file.name) is larger than 100 MB."
                continue
            }
            added.append(file)
        }
        model.addComposerFiles(added, for: draftKey)
        return added.count
    }

    /// What a paste carries (+ → Paste, or the field's own Paste) goes out with the next message.
    private func attachPasted(_ providers: [NSItemProvider], from: AnalyticsEvent.PasteFrom) {
        Task {
            let pasted = await PickedFile.load(providers)
            let added = append(pasted)
            let failure: AnalyticsEvent.PasteFailure? = pasted.isEmpty ? .unreadable : added == 0 ? .tooLarge : nil
            Analytics.shared.capture(.composerFilesPasted(from, files: added, failure: failure))
        }
    }

        /// Photos go out as JPEG: HEIC isn't something every agent can read.
        private func addPhotos(_ items: [PhotosPickerItem]) async {
            let stamp = Int(Date.now.timeIntervalSince1970)
            var picked: [OutgoingFile] = []
            for (i, item) in items.enumerated() {
                guard let data = try? await item.loadTransferable(type: Data.self),
                      let jpeg = ImageData.jpeg(data) else { continue }
                picked.append(OutgoingFile(name: "photo-\(stamp)-\(i + 1).jpg", data: jpeg))
            }
            append(picked)
        }

    private func mention(_ member: Bot) {
        guard let at = draft.lastIndex(of: "@") else { return }
        draft = String(draft[..<at]) + "@\(members.mention(member)) "
        focused = true
    }

    private func run(_ command: SlashCommand) {
        guard let bot else { return }
        switch command.action {
        case .side:
            fill("side")
        case .newSession:
            model.newSession(bot.id, via: .command)
            draft = ""
        case .plan:
            if holdsBackPlan(at: .command) { return }
            fill("plan")
        case .skill(let id), .agent(let id, _, _):
            fill(id)
        }
        focused = true
    }

    /// Where the bot's chat opens no plan thread (`planUnavailable`): says why instead, counts it, and returns true.
    private func holdsBackPlan(at: AnalyticsEvent.PlanUnavailableAt) -> Bool {
        guard let unavailable = bot?.planUnavailable else { return false }
        Analytics.shared.capture(.planUnavailable(reason: unavailable.reason, at: at))
        planHeldBack = unavailable.text
        return true
    }

    /// `/<name> ` in place of the `/partial` at the caret (the whole draft, when that's all it is).
    private func fill(_ name: String) {
        if let slash { input.fill(name, at: slash) } else { draft = "/\(name) " }
    }

    /// Return on a hardware keyboard: a new line at the cursor, and the field keeps the keyboard.
    /// An empty box gets none, also right after ⌘↩ sent it (the field submits after the shortcut).
    private func newline() {
        focused = true
        input.insertNewline()
    }

    private func submit() {
        // Sent once the words still on their way are in the box, with what was typed.
        if dictation.busy { return dictation.finish(thenSend: submit) }
        // A start still waiting (key check, permission) never opens the microphone after the send.
        dictation.stop()
        if thread == nil, start == nil, files.isEmpty, let command = SlashCommands.builtIn(for: bot, draft: draft, plans: model.startsPlans) { return run(command) }
        guard canSend else { return }
        if let start { return send(start) }
        // The store's copy follows the box a view update late: a transcript just put in is not in it yet.
        model.setComposerDraft(draft, for: draftKey)
        withAnimation(Motion.reduced(Motion.conversation, reduceMotion)) {
            guard model.sendComposerDraft(to: botId, draft: draftKey, replyTo: artifact?.replyQuote ?? replyingTo,
                                          thread: thread) else { return }
            draft = ""
            replyingTo = nil
            // The page has the screen again while the bot works on it.
            about?.fold(.sent)
        }
    }

    /// A new thread's send: the box keeps its text until the computer took it, which empties the draft.
    private func send(_ start: ComposerStart) {
        let text = draft
        starting = true
        Task {
            await start.send(text)
            starting = false
        }
    }
}

/// A new thread's box (the desktop's composer with `thread.send`): its draft, whether it can go, whether it takes the
/// keyboard (once), and the send.
struct ComposerStart {
    var draftKey: String
    var ready: Bool
    @Binding var takesKeyboard: Bool
    /// What it runs on, said at rest, and the button that changes it, where a chat's box has the bot's.
    var modelName: String?
    var modelButton = AnyView(EmptyView())
    /// Its choices over the box follow this.
    var opening: BoxOpening
    var send: (String) async -> Void
}
