import AuthenticationServices
import Foundation

/// What the iPhone reports, each with its properties (docs/reference/analytics-events.md). Bot and
/// message events come from the computer's host instead. Every value is a count, a boolean or a
/// name from these enums: nothing typed by the user can get in.
public enum AnalyticsEvent: Equatable, Sendable {
    case widgetOutsideStatusRecovered
    /// nil = couldn't be read; left out.
    case appOpened(notifications: Notifications? = nil, widgets: Int? = nil)
    case onboardingStepViewed(OnboardingStep)
    case onboardingCompleted(via: OnboardingVia)
    case signInStarted(SignInProvider)
    /// `cause` only with `.error`.
    case signInFailed(SignInProvider, reason: SignInFailure, cause: SignInCause? = nil)
    case signedIn(SignInProvider)
    case signedOut
    /// The signed-out computers moved into the account at sign-in: with this phone's keys, or to be scanned again.
    case signedOutPairingsMoved(computers: Int, keys: MovedKeys)
    case continuedWithoutAccount
    case computerFoundOnNetwork
    /// A computer refused this app's channel handshake (`reject unsupportedVersion`, close 4400): which side must update.
    case channelVersionRefused(needs: UpdateSide)
    /// The phone's copy of a computer started over (`cause`) on connecting or in the middle of the event stream
    /// (`during`). Until 2.65.0 one in the stream left the bot list empty until the app reconnected (#1391).
    case mirrorStartedOver(cause: MirrorReset, during: MirrorResetMoment)
    /// A Codync Cloud computer stayed behind this app's `minHost` for the whole wait for its update (#802): the app
    /// stopped showing it as updating. Once per wait.
    case cloudUpdateStalled
    case addToAccountAsked
    case addToAccountCompleted
    case addToAccountFailed(AddToAccountFailure)
    /// The user gave Codync Cloud the key to their own account with a cloud provider (`provider`: the cloud's id for it,
    /// such as `boat`); never the key or its hint.
    case cloudKeySaved(CloudKeyOutcome, provider: String)
    /// The user made another Codync Cloud computer on `provider` (the cloud's id for it); never its name.
    case cloudComputerCreated(CloudCreateOutcome, provider: String)
    /// The user added a machine already in their account with `provider` as a Codync Cloud computer.
    case cloudComputerImported(CloudImportOutcome, provider: String)
    /// The user opened `provider`'s free plan from its key sheet (the cloud's id for it).
    case cloudOfferOpened(provider: String)
    /// The user renamed one of their Codync Cloud computers; never the name.
    case cloudComputerRenamed(CloudRenameOutcome)
    /// The user deleted one of their Codync Cloud computers (`provider`: the cloud's id for the one it ran on).
    case cloudComputerDeleted(CloudDeleteOutcome, provider: String)
    /// The user deleted a Codync Cloud computer's snapshots (`provider`: the cloud's id for the one it runs on).
    case cloudSnapshotsDeleted(CloudDeleteOutcome, provider: String)
    /// The user removed the key to their own account with `provider` (the cloud's id for it).
    case cloudKeyRemoved(CloudRemoveOutcome, provider: String)
    /// `cause` only with `.other`.
    case pairingFailed(PairingFailure, cause: PairingCause? = nil)
    case computerPaired(via: PairVia, computer: ComputerID)
    /// The question a pairing link opened from outside the app asks first.
    case pairingLinkAnswered(PairingLinkAnswer)
    case accessRequested
    case accessRequestFailed(AccessFailure)
    case notificationsAnswered(granted: Bool, source: PromptSource)
    case notificationOpened(NotificationKind)
    case iconBadgeFailed(IconBadgeFailure)
    /// A tap on an agent setup terminal's sign-in keys: Copy link or Paste.
    case setupTerminalUsed(SetupTerminalAction)
    /// An agent setup terminal gave up: it didn't start, couldn't reattach, the computer no longer has it, or (Android) its
    /// typing wasn't confirmed.
    case setupTerminalFailed(SetupTerminalFailure)
    case settingChanged(Setting, on: Bool)
    /// How much a computer notifies on this device was picked.
    case notificationLevelSet(NotificationLevel)
    /// How a list is laid out, a choice in its filter menu (the desktop's): grouped, sorted.
    case listLayoutChanged(ListName, option: ListOption, on: Bool)
    /// A folded Threads heading showed a coral mark (once per app session): whose thread gave it and whether its
    /// computer shows bot threads' status. `bot` with it off is the folded-heading bug: 0 since its fix.
    case threadsHeadingMark(WorkTask.ThreadOrigin, botStatus: Bool)
    /// A drop on the Bots list didn't hold (desktop: landed on another computer's row it can't join). `grouped: false`
    /// is the merged-list bug (Group by computer off): 0 since its fix.
    case botDragRefused(grouped: Bool)
    /// New group chat, with more than one computer: one got the group, or why bots can't share one (each reason once while the form is open).
    case groupPlaced(GroupPlacement, computers: Int)
    /// The Threads list moved as a computer's first answer came after launch: the copy it opened with lacked or
    /// disagreed with *Show bot threads' status*, or listed no older threads the first page had. The `_without_copy`
    /// causes are the reorder-on-open bug fixed in 2.58.1: they fire only on a launch with no saved copy yet.
    case threadListMovedOnOpen(ThreadListMove)
    /// The Bots list said *No bots yet* of a computer that had bots still to send: the bug of a list that doesn't wait.
    case botListEmptyEarly
    /// The Bots list's Hidden section was unfolded (`open`) or folded, on this device.
    case hiddenSectionToggled(open: Bool)
    /// A hidden bot was shown in the Bots list again, from its row's menu in the Hidden section.
    case botUnhidden(UnhideSource)
    /// The message box took a command out whole: Backspace at the end of its capsule (a skill's, or any command leading the
    /// box). Where it stood, whether the field reported one character gone or several at once (two quick Backspaces,
    /// which once broke the capsule into text), and whether it stayed gone; never which command.
    case skillChipRemoved(ChipPlace, ChipDeletion, ChipOutcome)
    /// A sent message starting with a `/command` found no bot to read its commands from, so its bubble drew them as text
    /// (once a thread's: its entry carries the thread's id). Where the bubble was; never the text.
    case commandBubbleUnresolved(BubblePlace)
    /// A picture in a chat took another place than was kept for it, so the rows around it moved: nothing had said its size
    /// (`unknown`: an older computer's message, the first time this phone shows it), or what had was wrong. Once a picture.
    case chatPictureMoved(PicturePlace)
    /// Scrolling a chat stuttered: of the time a scroll ran, the share its frames came late was over what the eye forgives.
    /// Once per opened chat, with whether its bot worked meanwhile.
    case chatScrollStuttered(ScrollStutter, working: Bool)
    /// Glass turned light by itself, once per start of the app and reason.
    case glassLightened(LightGlassReason)
    /// The keyboard was still up a second after a drag down or a tap on empty ground should have put it away.
    case keyboardStayed(KeyboardGesture)
    case switchNoticeTruncated
    /// The bot of the open chat was deleted elsewhere (another device, the computer): the chat closes instead of
    /// staying on as an empty page.
    case openChatBotDeleted
    /// The bot details sheet showed nothing: its scroll sat past the end of the page on screen (a short page picked
    /// while a long one was scrolled far down).
    case detailsPageOutOfView
    /// An assistive technology scrolled a chat away from its newest message, and the chat still followed it: its
    /// next layout takes it back down.
    case chatScrollUndone
    /// Another agent's or login's models were looked at in a conversation's model panel: one was picked, or the panel
    /// closed without a change (#1605: looking alone used to switch).
    case agentBrowsed(AgentBrowse)
    case linkOpened(Link)
    /// No app opened a link the user tapped (iOS answered false).
    case linkOpenFailed(Link)
    case voiceCallStarted(VoiceEngine)
    /// A call went on while another page than its bot's chat was in front, once per call.
    case voiceCallLeftChat
    /// How one engine of a call fared, when it's replaced or the call ends: milliseconds until it was ready (nil:
    /// never), reconnects, the first phase stuck too long, why it failed.
    /// `searches`: with Gemini's Google Search on, the answers that came with its suggestions (never the query); nil when off.
    case voiceCallQuality(VoiceEngine, readyMs: Int?, reconnects: Int, stuck: VoiceStuck, failure: VoiceFailure, searches: Int? = nil)
    case screenViewed(Screen)
    /// A computer's screen stopped streaming after a while with nobody touching the app: the bot details' picture
    /// (`botComputer`) or the full viewer (`remoteScreen`).
    case remoteScreenPaused(Screen)
    /// A picture in a chat or the Library opened full size.
    case imagePreviewOpened
    /// Something done in the full-size viewer, or a picture copied from a message's menu; at most one `zoom` per opening.
    /// A download is reported when it ends, not when it starts.
    case imagePreviewAction(ImageAction, from: ImageFrom, outcome: ImageOutcome = .done)
    /// A connector's detail sheet opened, and what it showed then; nothing connects until Connect.
    case connectorDetailOpened(ConnectorFrom, state: ConnectorState)
    /// Connect tapped on a connector's detail sheet: what the tap did.
    case connectorConnectTapped(ConnectorFrom, step: ConnectStep)
    /// How a Connect ended; `error` only when it failed.
    case connectorConnectFinished(ConnectorFrom, outcome: ConnectOutcome)
    case reviewRequested(prompts: Int)
    case reviewLinkOpened
    /// The What's new window is on screen after an update (docs/features/whats-new.md).
    case whatsNewShown
    case settingsUndoPreserved
    /// A dev server opened, or its address copied; the host reports what it does itself.
    case devServerAction(DevServerUse)
    /// A voice note started from its beginning, or which step broke (`nil`: it played); never which note.
    case voiceNotePlayed(VoiceNoteFailure?)
    /// A dictation the message box showed is over: how, in which phase, and which engine heard it.
    case dictationEnded(DictationEnd)
    /// A press on the message box's Call button that began before Call was there, or just after it took another's place:
    /// it started no call.
    case callPressIgnored(replaced: CallReplaced)
    /// Dictation's microphone took this long (ms) to deliver its first sound while the bar already ran: what was said
    /// meanwhile was lost.
    case dictationSoundLate(Int)
    /// On-device speech ended, or couldn't start: in what, which of Apple's recognizers heard it (nil: it didn't get that
    /// far) and what went wrong (nil: nothing), both as CodyncSpeech names them; and whether the recognizer never gave the
    /// last words of something said in it.
    case onDeviceSpeech(SpeechUse, engine: String?, failure: String?, lastWordsMissing: Bool = false)
    /// A language's speech model was downloaded, for the first dictation or call in that language: how it ended, after
    /// how many seconds.
    case speechModelDownload(engine: String, SpeechDownload, seconds: Int)
    /// A shared PDF or text file shown in the app, or why it couldn't be (`nil`: it opened); never which file.
    case filePreviewOpened(SharedFile.Preview, PreviewFailure?)
    /// Find in a conversation opened.
    case conversationFindOpened
    /// A search in the find bar settled: whether it found anything, never the text.
    case conversationFindSearched(found: Bool)
    /// A quote at the top of a message was tapped: whether the quoted message was loaded and came into view.
    case quoteOpened(found: Bool)
    /// A conversation opened from its capsule in a chat. `concluded`: that round had brought a conclusion or an outcome
    /// (which shows in place, with no conversation found).
    case conversationOpened(found: Bool, concluded: Bool)
    /// The line that stands for talks which brought nothing, the records a round began with, or the steps that led to an answer was opened.
    case conversationUnfolded(ConversationFold, count: Int)
    /// A member's line about a task it started in a group was tapped: whether its thread was still there to open.
    case groupTaskOpened(found: Bool)
    /// A routine's line in the chat was tapped; `count`: how many runs it stands for.
    case routineNoticeOpened(count: Int)
    /// A manager's `Created bot …` line was tapped, which opens the new bot's chat.
    case createdBotOpened
    /// The line answered requests fold to was opened: how many it stands for.
    case requestsOpened(count: Int)
    /// Settings › Chat › Show routine runs was switched on this device.
    case routineRunsShown(on: Bool)
    /// A bot's fallbacks (or its threads') were put in another order in its settings form: dragged, or with VoiceOver.
    case fallbackReordered(via: ReorderVia)
    /// A fallback was removed at the bottom of its model panel; `left`: how many the list still has.
    case fallbackRemoved(left: Int)
    /// An agent's row in a bot's settings was tapped, which opens its model panel: which agent it was.
    case agentPanelOpened(AgentPanelPlace)
    /// A row of a task that needs the user was opened: its thread, or the chat at its card (found or not).
    case needsYouOpened(NeedsYouTarget)
    /// A row of a bot's threads outside its seats was opened: a thread that takes none, or a group chat.
    case outsideThreadOpened(OutsideThread)
    /// A plan thread's plan was shown (its sheet, or another version picked in it): which version, never its text.
    case planViewed(version: Int)
    /// A plan link under a thread's bar was tapped: the thread it names (a plan's working thread, or a working thread's
    /// plan), and whether it opened over the thread the link is on, so Back returns there (Android opened it in that
    /// thread's place until 2.58.1).
    case planLinkOpened(PlanLink, stacked: Bool)
    /// A Plan item (+ → Plan, or `/plan` in the list) chosen where the bot's chat opens no plan thread: why (the host's
    /// `planUnavailable.reason`) and where. The host's own `plan_unavailable` counts its refusals (`at`: open, turn, switch).
    case planUnavailable(reason: String, at: PlanUnavailableAt)
    /// A tap on a computer's heading in the bot list: what it did (fold its bots, or reconnect).
    case computerHeadingTapped(ComputerHeadingTarget)
    /// The drawer closed again: which list was in it, what had opened it, and what closed it.
    case drawerUsed(DrawerList, DrawerOpening, DrawerEnd)
    /// The window has room for the list and the page beside each other, where there is no drawer: as the app starts, or made so.
    case sidebarShown
    /// A finger slid along the row of tabs: whether another tab was picked as it lifted, and how the iPhone drew the lens.
    case tabsSlid(picked: Bool, lens: TabLens)
    /// The model panel was opened from a message box at rest, where the model's button doesn't show: by what.
    case messageBoxModelOpened(MessageBoxModel)
    /// What was opened from a message box that was written in closed: whether the writing went on.
    case messageBoxReturned(writing: Bool)
    /// A new thread was asked for: where.
    case newThreadOpened(NewThreadPlace)
    /// The thread the Threads tab was to show isn't on its computer any more: where it came from.
    case threadGone(AwaitedThread)
    /// A search on the More tab: what a tap opened from it, or how it was closed when nothing was; `error` only with `failed`.
    case moreSearched(MoreSearch, error: MoreSearchError? = nil)
    /// The notice that a bot would keep two memories (its harness's own and Codync's), answered: turned on or not.
    case memoryBothOnAnswered(confirmed: Bool)
    /// Something from another app's share sheet handed to a bot, or why it wasn't; never names or content.
    case shareSent(ShareSent)
    /// Files pasted into a message box, from its field's own Paste or its + menu: how many attached, or that none
    /// could be read; never names or content.
    case composerFilesPasted(PasteFrom, files: Int, failure: PasteFailure? = nil)
    /// The message box over an artifact opened out of its button, or folded back into it: what did that, and whether it
    /// held an unsent message then, never its words.
    case artifactBoxToggled(open: Bool, by: ArtifactBoxToggle, draft: Bool)
    /// The message box's camera card opened (+ → Camera).
    case composerCameraOpened
    /// The camera card closed: a photo attached, cancelled, or why it took none (access off, no camera, a failure's
    /// category), with the lens it was on. Never the photo.
    case composerCameraClosed(CameraOutcome, lens: CameraLens)
    /// A message box's saved draft came back without `files` of its files: their kept copies were gone or unreadable.
    case draftFilesRestoreFailed(files: Int)

    public enum Notifications: String, Sendable { case allowed, denied, notAsked = "not_asked" }
    public enum OnboardingStep: String, Sendable { case welcome, choose, install, scan, cloud }
    public enum ReorderVia: String, Sendable { case drag, accessibility }
    /// How looking at another agent's models ended.
    public enum AgentBrowse: String, Sendable { case picked, left }
    /// Whose agent: the bot's own, one of its fallbacks, its threads' (or one of theirs), or dreaming's.
    public enum AgentPanelPlace: String, Sendable { case agent, fallback, threads, threadFallback = "thread_fallback", dreaming }
    public enum OnboardingVia: String, Sendable { case paired, account, cloud, skipped }
    public enum SignInProvider: String, Sendable { case apple, google, github }
    public enum SignInFailure: String, Sendable { case cancelled, verification, error }

    /// What a sign-in that ended in `.error` ran into, the same on every client: the app adds `.refused` for Clerk's
    /// own errors, which this package can't see.
    public enum SignInCause: String, Sendable {
        case notConfigured = "not_configured", notReady = "not_ready", network, refused, provider, other

        public init(_ error: any Error) {
            switch error {
            case is URLError: self = .network
            // Not the user closing it (`canceled`, `canceledLogin`): that is `cancelled`, decided before this.
            case is ASAuthorizationError, is ASWebAuthenticationSessionError: self = .provider
            default: self = .other
            }
        }
    }
    public enum MovedKeys: String, Sendable { case moved, rescan }
    public enum PairVia: String, Sendable { case qr, link, account }
    public enum PairingLinkAnswer: String, Sendable { case pair, cancel }
    public enum AccessFailure: String, Sendable { case denied, expired, cancelled }
    /// Why the phone's copy of a computer started over: another host database, or its revision went back.
    public enum MirrorReset: String, Sendable {
        case otherHost = "other_host", hostRewound = "host_rewound"
    }
    /// When it did: on a link's hello before the stream (Android), or in the event stream.
    public enum MirrorResetMoment: String, Sendable { case connect, stream }
    public enum UpdateSide: String, Sendable {
        case host, app

        public init(_ mismatch: VersionMismatch) {
            if case .updateHost = mismatch { self = .host } else { self = .app }
        }
    }
    public enum PromptSource: String, Sendable { case settings, widgets }
    public enum IconBadgeFailure: String, Sendable { case notAllowed = "not_allowed", other }
    public enum SetupTerminalAction: String, Sendable { case copyLink = "copy_link", paste }
    /// `start`: it didn't start and the computer didn't answer; `refused`: the computer refused the start; `outdatedHost`:
    /// the computer's Codync is too old for it.
    public enum SetupTerminalFailure: String, Sendable { case start, refused, outdatedHost = "outdated_host", reconnect, gone, input }
    public enum Setting: String, Sendable { case push, liveActivities = "live_activities", iconBadge = "icon_badge" }
    public enum ListName: String, Sendable { case bots, threads }
    /// Why the Threads list moved on open (`threadListMovedOnOpen`).
    public enum ThreadListMove: String, Sendable {
        case statusWithoutCopy = "status_without_copy", statusSwitched = "status_switched", olderWithoutCopy = "older_without_copy"

        /// The first hello's switch (`now`) against the one the list opened sorted by (`shown`, from the copy `cached`):
        /// nil when they agree.
        public static func status(shown: Bool, cached: Bool?, now: Bool) -> Self? {
            shown == now ? nil : cached == nil ? .statusWithoutCopy : .statusSwitched
        }

        /// The first page since launch (`opening`) onto a list that listed none: nil unless it brought rows.
        public static func older(opening: Bool, listed: Bool, paged: Bool) -> Self? {
            opening && !listed && paged ? .olderWithoutCopy : nil
        }
    }
    /// Where a command capsule stood in the message box: leading it, or later in the text.
    public enum ChipPlace: String, Sendable { case start, text }
    /// How many characters the field reported gone in the edit that took a capsule out.
    public enum ChipDeletion: String, Sendable { case one, several }
    /// Whether the box or its saved draft held the rest of a capsule again right after it was taken out.
    public enum ChipOutcome: String, Sendable { case gone, cameBack = "came_back" }
    public enum BubblePlace: String, Sendable { case chat, thread }
    public enum PicturePlace: String, Sendable { case unknown, wrong }
    /// How late a scroll's frames came, in milliseconds a second (Apple calls more than 10 critical).
    public enum ScrollStutter: String, Sendable {
        case over10 = "over_10", over50 = "over_50"

        /// Nil while there is too little scrolling to say, and for one that was smooth.
        public init?(late: TimeInterval, of scrolled: TimeInterval) {
            guard scrolled >= 1 else { return nil }
            switch late / (scrolled + late) * 1000 {
            case ..<10: return nil
            case ..<50: self = .over10
            default: self = .over50
            }
        }
    }
    public enum ListOption: String, Sendable { case folder, bot, computer, status, activity }
    public enum Link: String, Sendable {
        case github, issues, appStore = "app_store", demo, tailscale, privacy, installCommand = "install_command", installLink = "install_link",
             whatsNewFilm = "whats_new_film", docs, pullRequest = "pull_request", markdown,
             bareUrl = "bare_url"
    }
    public enum ImageAction: String, Sendable { case zoom, copyImage = "copy_image", copyName = "copy_name", download }
    /// Where it was done: inside the full-size viewer, or from a picture's menu in a chat while the viewer is closed.
    public enum ImageFrom: String, Sendable { case viewer, menu }
    /// How it went; `zoom` and `copy_name` are always done.
    public enum ImageOutcome: Equatable, Sendable {
        case done, failed(ImageError)
    }
    /// Why a picture action failed: its bytes aren't there, it couldn't be read or encoded, the pasteboard write
    /// failed, or a download failed. Never the picture or its name.
    public enum ImageError: String, Sendable { case unavailable, convert, clipboard, transfer }
    /// Where a connector's detail sheet opened: the Extensions page's catalog, the search over the phones' cards, or a
    /// chat's connection request.
    public enum ConnectorFrom: String, Sendable { case extensions, search, chat }
    /// What a connector's detail sheet showed as it opened.
    public enum ConnectorState: String, Sendable {
        case notConnected = "not_connected", connected, needsSignIn = "needs_sign_in", needsRuntime = "needs_runtime"
    }
    /// What a Connect tap did: showed where it runs and its keys, installed it, or started its sign-in.
    public enum ConnectStep: String, Sendable { case setup, install, signIn = "sign_in" }
    /// How a Connect ended: connected, its sign-in cancelled (the sheet stays as it was), or which step failed.
    public enum ConnectOutcome: Equatable, Sendable {
        case connected, cancelled, failed(ConnectFailure)
    }
    /// Which step of a Connect failed.
    public enum ConnectFailure: String, Sendable { case install, signIn = "sign_in", verify, other }
    public enum PasteFrom: String, Sendable { case field, menu }
    /// What opened the message box over an artifact (its button, or a draft left in it) or folded it away (the box's own
    /// button, or a message sent).
    public enum ArtifactBoxToggle: String, Sendable { case button, draft, sent }
    public enum PasteFailure: String, Sendable { case unreadable, tooLarge = "too_large" }
    public enum DevServerUse: String, Sendable { case open, copy }
    public enum VoiceNoteFailure: String, Sendable { case load, playback }
    /// `load`: the file didn't arrive whole; `content`: damaged, locked or not UTF-8.
    public enum PreviewFailure: String, Sendable { case load, content }
    /// One share: how it ended, how many files went, whether it had text, and whether its bot came from Recent.
    /// Codable: the share extension can't send analytics, so it leaves this for the app (`Analytics.queueShare`).
    public struct ShareSent: Codable, Equatable, Sendable {
        public enum Outcome: String, Codable, Sendable { case sent, queued, failed }
        public enum Failure: String, Codable, Sendable { case offline, unreachable, unauthorized, read, upload, send }
        public var outcome: Outcome
        public var error: Failure?
        public var files: Int
        public var text: Bool
        public var recent: Bool

        public init(_ outcome: Outcome, error: Failure? = nil, files: Int, text: Bool, recent: Bool) {
            self.outcome = outcome
            self.error = error
            self.files = files
            self.text = text
            self.recent = recent
        }
    }
    public enum ComputerHeadingTarget: String, Sendable { case fold, reconnect }
    public enum DrawerList: String, Sendable { case bots, threads }
    public enum DrawerOpening: String, Sendable { case swipe, button }
    /// `row`: one was tapped; `new`: its New thread was; `closed`: the page was taken back without one; `left`: a link, an
    /// alert or a shortcut opened something else.
    public enum DrawerEnd: String, Sendable { case row, new, closed, left }
    /// `settings`: Reduce Transparency is on; `compiling`, `failed`: no shader yet, or none at all.
    public enum TabLens: String, Sendable { case drawn, settings, compiling, failed }
    /// `fallback`: the ↪ on its row; `action`: VoiceOver's action on the box.
    public enum MessageBoxModel: String, Sendable { case fallback, action }
    /// `drawer`: the + over the thread list; `tab`: a second tap on the Threads tab.
    public enum NewThreadPlace: String, Sendable { case drawer, tab }
    /// `launch`: the one shown last; `notification`: a tapped one's.
    public enum AwaitedThread: String, Sendable { case launch, notification }
    /// `left`: closed over results; `nothing`: closed without any; `failed`: closed while something couldn't be answered.
    public enum MoreSearch: String, Sendable { case workflow, agent, skill, connector, left, nothing, failed }
    /// `unreachable`: the computer couldn't be reached; `catalog`: it could, but got no skills or connectors to list.
    public enum MoreSearchError: String, Sendable { case unreachable, catalog }
    public enum ConversationFold: String, Sendable { case talks, records, steps }
    public enum OutsideThread: String, Sendable { case thread, reply, question }
    public enum PlanLink: String, Sendable { case working, plan }
    /// `menu`: the + menu's Plan; `command`: `/plan` picked from the list, or sent bare.
    public enum PlanUnavailableAt: String, Sendable { case menu, command }
    public enum NeedsYouTarget: String, Sendable { case thread, card, noCard = "no_card" }
    public enum UnhideSource: String, Sendable { case list }
    public enum VoiceEngine: String, Sendable { case onDevice = "on_device", openai, gemini, cloud }
    public enum VoiceStuck: String, Sendable { case none, connecting, reconnecting, speaking }
    public enum VoiceFailure: String, Sendable { case none, microphone, connection, provider }
    /// The button Call took the place of, in the message box.
    public enum CallReplaced: String, Sendable { case interrupt, stop, send }
    /// How a dictation into the message box ended (`dictation_ended`).
    public struct DictationEnd: Equatable, Sendable {
        /// `discarded`: its X. `interrupted`: another chat, a call, the camera or another app's audio.
        public enum Outcome: String, Sendable { case stopped, sent, discarded, interrupted, failed }
        public enum Phase: String, Sendable { case downloading, listening, transcribing }

        let outcome: Outcome
        let during: Phase
        /// Who transcribed it; nil on device.
        let provider: VoiceProvider?

        public init(outcome: Outcome, during: Phase, provider: VoiceProvider?) {
            self.outcome = outcome
            self.during = during
            self.provider = provider
        }
    }

    public enum SpeechUse: String, Sendable { case dictation, call }
    public enum SpeechDownload: Equatable, Sendable { case installed, cancelled, failed(String) }
    public enum Screen: String, Sendable {
        case bots, state, chat, botDetails = "bot_details", botComputer = "bot_computer", memory, routines, marketplace
        case settings, computers, usage, account, pairing, voiceSettings = "voice_settings", remoteScreen = "remote_screen", ownBrowser = "own_browser"
        case more, browserSessions = "browser_sessions"
        case library, artifact, network, thread, newThread = "new_thread", allWork = "all_work", threadUsage = "thread_usage"
        case workflows, workflow, workflowRun, workflowStep
    }

    public enum NotificationKind: String, Sendable {
        case done, needsInput = "needs_input", failed

        /// The alert's APNs category (the host's alert kind); nil for anything else.
        public init?(category: String) {
            switch category {
            case "done": self = .done
            case "needsInput": self = .needsInput
            case "failed": self = .failed
            default: return nil
            }
        }
    }

    /// `saved`; `refused`: the cloud or the provider turned the key down (what to fix was shown); `failed`: anything else.
    public enum CloudKeyOutcome: String, Sendable {
        case saved, refused, failed

        public init(_ error: any Error) {
            self = (error as? CloudError)?.code == "keyRefused" ? .refused : .failed
        }
    }

    /// `created`; `refused`: the cloud said what to fix (`409`: at the limit or no key, or the provider turned the key
    /// down); `failed`: anything else.
    public enum CloudCreateOutcome: String, Sendable {
        case created, refused, failed

        public init(_ error: any Error) {
            let cloud = error as? CloudError
            self = cloud?.status == 409 || cloud?.code == "keyRefused" ? .refused : .failed
        }
    }

    /// `imported`; `refused`: the cloud said what to fix (the limit, the key); `failed`: anything else.
    public enum CloudImportOutcome: String, Sendable {
        case imported, refused, failed

        public init(_ error: any Error) {
            self = CloudCreateOutcome(error) == .refused ? .refused : .failed
        }
    }

    public enum CloudRenameOutcome: String, Sendable {
        case renamed, failed
    }

    /// `deleted`; `refused`: the cloud said no (`409`: its snapshots while it sleeps); `failed`: anything else.
    public enum CloudDeleteOutcome: String, Sendable {
        case deleted, refused, failed

        public init(_ error: any Error) {
            self = (error as? CloudError)?.status == 409 ? .refused : .failed
        }
    }

    /// `removed`; `refused`: the cloud said no (`409`: a computer still runs on that provider); `failed`: anything else.
    public enum CloudRemoveOutcome: String, Sendable {
        case removed, refused, failed

        public init(_ error: any Error) {
            self = (error as? CloudError)?.status == 409 ? .refused : .failed
        }
    }

    public enum AddToAccountFailure: String, Sendable {
        case declined, certificate, unreachable, other

        public init(_ error: any Error) {
            switch error {
            case let host as HostError where host.isTransient: self = .unreachable
            case let HostError.http(_, message) where message == "The computer stayed out of this account.": self = .declined
            case let HostError.http(_, message) where message.hasPrefix("Couldn't confirm your Codync account"): self = .certificate
            case let cloud as CloudError where cloud.code == "noCertificate": self = .certificate
            case let cloud as CloudError where cloud.isTransient: self = .unreachable
            case is URLError: self = .unreachable
            default: self = .other
            }
        }
    }

    public enum PairingFailure: String, Sendable {
        case notPairingLink = "not_pairing_link", outdatedHost = "outdated_host", invalid
        case expired, unauthorized, unreachable, timeout, upgradeRequired = "upgrade_required", other

        /// nil when pairing was called off rather than failed (the account changed meanwhile).
        public init?(_ error: any Error) {
            switch error {
            case let problem as Pairing.Problem:
                self = switch problem {
                case .notPairingLink: .notPairingLink
                case .outdatedHost: .outdatedHost
                case .invalid: .invalid
                }
            case let host as HostError:
                self = switch host {
                case .upgradeRequired, .versionRefused(.updateApp), .versionRefused(.appFloor): .upgradeRequired
                case .versionRefused(.updateHost): .outdatedHost
                case .unreachableDirectly: .unreachable
                // The host turns down a pairing code that expired or was already used, and a phone it doesn't
                // let in: another account's, one it can't confirm, or one its user declined.
                case let .http(403, message): message.hasPrefix("This pairing code expired") ? .expired : .unauthorized
                case .unauthorized, .http(401, _): .unauthorized
                case .unreachable, .computerOffline, .computerWaking: .unreachable
                case .http: .other
                }
            case let url as URLError: self = url.code == .timedOut ? .timeout : .unreachable
            case is CancellationError: return nil
            default: self = .other
            }
        }
    }

    /// What a pairing that failed as `.other` ran into, the same on both phones.
    public enum PairingCause: String, Sendable {
        /// Signed in, with no certificate from the account and none kept that's still valid (offline).
        case noCertificate = "no_certificate"
        /// Signed out, and the computer shows no Wi-Fi or Tailscale address.
        case noDirectAddress = "no_direct_address"
        case shortCodeNeedsAccount = "short_code_needs_account"
        /// The Codync cloud turned it down (a short code that's spent, an account it couldn't confirm).
        case cloud
        /// The computer answered with another HTTP status.
        case host
        /// An answer that couldn't be read.
        case decode
        case other

        public init(_ error: any Error) {
            switch error {
            case let cloud as CloudError:
                self = switch cloud.code {
                case "noCertificate": .noCertificate
                case "noDirectAddress": .noDirectAddress
                case "signInForShortCode": .shortCodeNeedsAccount
                default: .cloud
                }
            case HostError.http: self = .host
            case is DecodingError: self = .decode
            default: self = .other
            }
        }
    }

    /// `pairing_failed` for `error`, with its cause when it's `.other`; nil when pairing was called off.
    public static func pairingFailure(_ error: any Error) -> AnalyticsEvent? {
        guard let reason = PairingFailure(error) else { return nil }
        return .pairingFailed(reason, cause: reason == .other ? PairingCause(error) : nil)
    }

    var name: String {
        switch self {
        case .widgetOutsideStatusRecovered: "widget_outside_status_recovered"
        case .appOpened: "app_opened"
        case .onboardingStepViewed: "onboarding_step_viewed"
        case .onboardingCompleted: "onboarding_completed"
        case .signInStarted: "sign_in_started"
        case .signInFailed: "sign_in_failed"
        case .signedIn: "signed_in"
        case .signedOut: "signed_out"
        case .signedOutPairingsMoved: "signed_out_pairings_moved"
        case .continuedWithoutAccount: "continued_without_account"
        case .computerFoundOnNetwork: "computer_found_on_network"
        case .channelVersionRefused: "channel_version_refused"
        case .mirrorStartedOver: "mirror_started_over"
        case .cloudUpdateStalled: "cloud_update_stalled"
        case .addToAccountAsked: "add_to_account_asked"
        case .addToAccountCompleted: "add_to_account_completed"
        case .addToAccountFailed: "add_to_account_failed"
        case .cloudKeySaved: "cloud_key_saved"
        case .cloudComputerCreated: "cloud_computer_created"
        case .cloudComputerImported: "cloud_computer_imported"
        case .cloudOfferOpened: "cloud_offer_opened"
        case .cloudComputerRenamed: "cloud_computer_renamed"
        case .cloudComputerDeleted: "cloud_computer_deleted"
        case .cloudSnapshotsDeleted: "cloud_snapshots_deleted"
        case .cloudKeyRemoved: "cloud_key_removed"
        case .pairingFailed: "pairing_failed"
        case .computerPaired: "computer_paired"
        case .pairingLinkAnswered: "pairing_link_answered"
        case .accessRequested: "access_requested"
        case .accessRequestFailed: "access_request_failed"
        case .notificationsAnswered: "notifications_answered"
        case .notificationOpened: "notification_opened"
        case .iconBadgeFailed: "icon_badge_failed"
        case .setupTerminalUsed: "setup_terminal_used"
        case .setupTerminalFailed: "setup_terminal_failed"
        case .settingChanged: "setting_changed"
        case .notificationLevelSet: "notification_level_set"
        case .listLayoutChanged: "list_layout_changed"
        case .threadsHeadingMark: "threads_heading_mark"
        case .botDragRefused: "bot_drag_refused"
        case .groupPlaced: "group_placed"
        case .threadListMovedOnOpen: "thread_list_moved_on_open"
        case .botListEmptyEarly: "bot_list_empty_early"
        case .hiddenSectionToggled: "hidden_section_toggled"
        case .botUnhidden: "bot_unhidden"
        case .skillChipRemoved: "skill_chip_removed"
        case .switchNoticeTruncated: "switch_notice_truncated"
        case .commandBubbleUnresolved: "command_bubble_unresolved"
        case .chatPictureMoved: "chat_picture_moved"
        case .chatScrollStuttered: "chat_scroll_stuttered"
        case .glassLightened: "glass_lightened"
        case .keyboardStayed: "keyboard_stayed"
        case .openChatBotDeleted: "open_chat_bot_deleted"
        case .detailsPageOutOfView: "details_page_out_of_view"
        case .chatScrollUndone: "chat_scroll_undone"
        case .agentBrowsed: "agent_browsed"
        case .linkOpened: "link_opened"
        case .linkOpenFailed: "link_open_failed"
        case .voiceCallStarted: "voice_call_started"
        case .voiceCallLeftChat: "voice_call_left_chat"
        case .voiceCallQuality: "voice_call_quality"
        case .screenViewed: "screen_viewed"
        case .remoteScreenPaused: "remote_screen_paused"
        case .imagePreviewOpened: "image_preview_opened"
        case .imagePreviewAction: "image_preview_action"
        case .connectorDetailOpened: "connector_detail_opened"
        case .connectorConnectTapped: "connector_connect_tapped"
        case .connectorConnectFinished: "connector_connect_finished"
        case .reviewRequested: "review_requested"
        case .reviewLinkOpened: "review_link_opened"
        case .whatsNewShown: "whats_new_shown"
        case .settingsUndoPreserved: "settings_undo_preserved"
        case .devServerAction: "dev_server_action"
        case .voiceNotePlayed: "voice_note_played"
        case .dictationEnded: "dictation_ended"
        case .callPressIgnored: "call_press_ignored"
        case .dictationSoundLate: "dictation_sound_late"
        case .onDeviceSpeech: "on_device_speech"
        case .speechModelDownload: "speech_model_download"
        case .filePreviewOpened: "file_preview_opened"
        case .conversationFindOpened: "conversation_find_opened"
        case .conversationFindSearched: "conversation_find_searched"
        case .quoteOpened: "quote_opened"
        case .conversationOpened: "conversation_opened"
        case .conversationUnfolded: "conversation_unfolded"
        case .groupTaskOpened: "group_task_opened"
        case .routineNoticeOpened: "routine_notice_opened"
        case .createdBotOpened: "created_bot_opened"
        case .requestsOpened: "requests_opened"
        case .routineRunsShown: "routine_runs_shown"
        case .fallbackReordered: "fallback_reordered"
        case .fallbackRemoved: "fallback_removed"
        case .agentPanelOpened: "agent_panel_opened"
        case .needsYouOpened: "needs_you_opened"
        case .outsideThreadOpened: "outside_thread_opened"
        case .planLinkOpened: "plan_link_opened"
        case .planViewed: "plan_viewed"
        case .planUnavailable: "plan_unavailable"
        case .computerHeadingTapped: "computer_heading_tapped"
        case .drawerUsed: "drawer_used"
        case .sidebarShown: "sidebar_shown"
        case .tabsSlid: "tabs_slid"
        case .messageBoxModelOpened: "message_box_model_opened"
        case .messageBoxReturned: "message_box_returned"
        case .newThreadOpened: "new_thread_opened"
        case .threadGone: "thread_gone"
        case .moreSearched: "more_searched"
        case .memoryBothOnAnswered: "memory_both_on_answered"
        case .shareSent: "share_sent"
        case .composerFilesPasted: "composer_files_pasted"
        case .artifactBoxToggled: "artifact_box_toggled"
        case .composerCameraOpened: "composer_camera_opened"
        case .composerCameraClosed: "composer_camera_closed"
        case .draftFilesRestoreFailed: "draft_files_restore_failed"
        }
    }

    var properties: [String: Analytics.Value] {
        switch self {
        case .widgetOutsideStatusRecovered: return [:]
        case let .appOpened(notifications, widgets):
            var p: [String: Analytics.Value] = [:]
            p["notifications"] = notifications.map { .string($0.rawValue) }
            p["widgets"] = widgets.map(Analytics.Value.int)
            return p
        case let .onboardingStepViewed(step): return ["step": .string(step.rawValue)]
        case let .onboardingCompleted(via): return ["via": .string(via.rawValue)]
        case let .signInStarted(provider), let .signedIn(provider): return ["provider": .string(provider.rawValue)]
        case let .signInFailed(provider, reason, cause):
            var p: [String: Analytics.Value] = ["provider": .string(provider.rawValue), "reason": .string(reason.rawValue)]
            p["cause"] = cause.map { .string($0.rawValue) }
            return p
        case .signedOut, .accessRequested, .continuedWithoutAccount, .computerFoundOnNetwork, .addToAccountAsked,
             .addToAccountCompleted, .imagePreviewOpened, .whatsNewShown, .settingsUndoPreserved, .conversationFindOpened, .openChatBotDeleted, .createdBotOpened,
             .detailsPageOutOfView, .chatScrollUndone, .composerCameraOpened, .botListEmptyEarly, .voiceCallLeftChat, .sidebarShown: return [:]
        case let .agentBrowsed(outcome): return ["outcome": .string(outcome.rawValue)]
        case let .conversationFindSearched(found), let .quoteOpened(found), let .groupTaskOpened(found): return ["found": .bool(found)]
        case let .conversationOpened(found, concluded): return ["found": .bool(found), "concluded": .bool(concluded)]
        case let .conversationUnfolded(what, count): return ["what": .string(what.rawValue), "count": .int(count)]
        case let .computerHeadingTapped(target): return ["target": .string(target.rawValue)]
        case let .drawerUsed(list, by, ended):
            return ["list": .string(list.rawValue), "by": .string(by.rawValue), "ended": .string(ended.rawValue)]
        case let .messageBoxModelOpened(by): return ["by": .string(by.rawValue)]
        case let .messageBoxReturned(writing): return ["writing": .bool(writing)]
        case let .tabsSlid(picked, lens): return ["picked": .bool(picked), "lens": .string(lens.rawValue)]
        case let .newThreadOpened(by): return ["by": .string(by.rawValue)]
        case let .threadGone(from): return ["from": .string(from.rawValue)]
        case let .moreSearched(outcome, error):
            var p: [String: Analytics.Value] = ["outcome": .string(outcome.rawValue)]
            p["error"] = error.map { .string($0.rawValue) }
            return p
        case let .memoryBothOnAnswered(confirmed): return ["confirmed": .bool(confirmed)]
        case let .outsideThreadOpened(kind): return ["kind": .string(kind.rawValue)]
        case let .needsYouOpened(target): return ["target": .string(target.rawValue)]
        case let .planViewed(version): return ["version": .int(version)]
        case let .planUnavailable(reason, at): return ["reason": .string(reason), "at": .string(at.rawValue)]
        case let .routineNoticeOpened(count), let .requestsOpened(count): return ["count": .int(count)]
        case let .routineRunsShown(on): return ["on": .bool(on)]
        case let .fallbackReordered(via): return ["via": .string(via.rawValue)]
        case let .fallbackRemoved(left): return ["left": .int(left)]
        case let .agentPanelOpened(place): return ["place": .string(place.rawValue)]
        case let .planLinkOpened(to, stacked): return ["to": .string(to.rawValue), "stacked": .bool(stacked)]
        case let .addToAccountFailed(reason): return ["reason": .string(reason.rawValue)]
        case let .imagePreviewAction(action, from, outcome):
            var p: [String: Analytics.Value] = ["action": .string(action.rawValue), "from": .string(from.rawValue)]
            switch outcome {
            case .done: p["outcome"] = .string("done")
            case let .failed(error): p["outcome"] = .string("failed"); p["error"] = .string(error.rawValue)
            }
            return p
        case let .connectorDetailOpened(from, state): return ["from": .string(from.rawValue), "state": .string(state.rawValue)]
        case let .connectorConnectTapped(from, step): return ["from": .string(from.rawValue), "step": .string(step.rawValue)]
        case let .connectorConnectFinished(from, outcome):
            var p: [String: Analytics.Value] = ["from": .string(from.rawValue)]
            switch outcome {
            case .connected: p["outcome"] = .string("connected")
            case .cancelled: p["outcome"] = .string("cancelled")
            case let .failed(error): p["outcome"] = .string("failed"); p["error"] = .string(error.rawValue)
            }
            return p
        case let .cloudKeySaved(outcome, provider): return ["outcome": .string(outcome.rawValue), "provider": .string(provider)]
        case let .cloudComputerCreated(outcome, provider): return ["outcome": .string(outcome.rawValue), "provider": .string(provider)]
        case let .cloudComputerImported(outcome, provider): return ["outcome": .string(outcome.rawValue), "provider": .string(provider)]
        case let .cloudOfferOpened(provider): return ["provider": .string(provider)]
        case let .cloudComputerRenamed(outcome): return ["outcome": .string(outcome.rawValue)]
        case let .cloudComputerDeleted(outcome, provider), let .cloudSnapshotsDeleted(outcome, provider):
            return ["outcome": .string(outcome.rawValue), "provider": .string(provider)]
        case let .cloudKeyRemoved(outcome, provider): return ["outcome": .string(outcome.rawValue), "provider": .string(provider)]
        case let .signedOutPairingsMoved(computers, keys): return ["computers": .int(computers), "keys": .string(keys.rawValue)]
        case let .pairingFailed(reason, cause):
            var p: [String: Analytics.Value] = ["reason": .string(reason.rawValue)]
            p["cause"] = cause.map { .string($0.rawValue) }
            return p
        case let .channelVersionRefused(needs): return ["needs": .string(needs.rawValue)]
        case let .mirrorStartedOver(cause, during): return ["cause": .string(cause.rawValue), "during": .string(during.rawValue)]
        case .cloudUpdateStalled: return [:]
        case let .computerPaired(via, computer):
            return ["via": .string(via.rawValue), "computer": .string(Analytics.computerTag(computer))]
        case let .pairingLinkAnswered(answer): return ["answer": .string(answer.rawValue)]
        case let .accessRequestFailed(reason): return ["reason": .string(reason.rawValue)]
        case let .notificationsAnswered(granted, source): return ["granted": .bool(granted), "source": .string(source.rawValue)]
        case let .notificationOpened(kind): return ["kind": .string(kind.rawValue)]
        case let .iconBadgeFailed(reason): return ["reason": .string(reason.rawValue)]
        case let .setupTerminalUsed(action): return ["action": .string(action.rawValue)]
        case let .setupTerminalFailed(reason): return ["reason": .string(reason.rawValue)]
        case let .settingChanged(setting, on): return ["setting": .string(setting.rawValue), "on": .bool(on)]
        case let .notificationLevelSet(level): return ["level": .string(level.rawValue)]
        case let .listLayoutChanged(list, option, on): return ["list": .string(list.rawValue), "option": .string(option.rawValue), "on": .bool(on)]
        case let .threadsHeadingMark(source, botStatus): return ["source": .string(source.rawValue), "bot_status": .bool(botStatus)]
        case let .botDragRefused(grouped): return ["grouped": .bool(grouped)]
        case let .groupPlaced(placement, computers): return placement.properties.merging(["computers": .int(computers)]) { own, _ in own }
        case let .threadListMovedOnOpen(cause): return ["cause": .string(cause.rawValue)]
        case let .hiddenSectionToggled(open): return ["open": .bool(open)]
        case let .botUnhidden(source): return ["source": .string(source.rawValue)]
        case let .skillChipRemoved(place, deleted, outcome):
            return ["place": .string(place.rawValue), "deleted": .string(deleted.rawValue), "outcome": .string(outcome.rawValue)]
        case .switchNoticeTruncated: return [:]
        case let .commandBubbleUnresolved(place): return ["where": .string(place.rawValue)]
        case let .chatPictureMoved(place): return ["size": .string(place.rawValue)]
        case let .glassLightened(reason): return ["reason": .string(reason.rawValue)]
        case let .keyboardStayed(gesture): return ["by": .string(gesture.rawValue)]
        case let .chatScrollStuttered(stutter, working): return ["late": .string(stutter.rawValue), "working": .bool(working)]
        case let .linkOpened(link), let .linkOpenFailed(link): return ["link": .string(link.rawValue)]
        case let .voiceCallStarted(engine): return ["engine": .string(engine.rawValue)]
        case let .voiceCallQuality(engine, readyMs, reconnects, stuck, failure, searches):
            var p: [String: Analytics.Value] = ["engine": .string(engine.rawValue), "reconnects": .int(reconnects),
                                                "stuck": .string(stuck.rawValue), "failure": .string(failure.rawValue)]
            p["ready_ms"] = readyMs.map(Analytics.Value.int)
            if let searches { p["google_search"] = .bool(true); p["searches"] = .int(searches) }
            return p
        case let .reviewRequested(prompts):
            return ["prompts": .int(prompts), "policy": .string("v2")]
        case .reviewLinkOpened: return ["source": .string("settings")]
        case let .devServerAction(use): return ["action": .string(use.rawValue)]
        case let .dictationEnded(end):
            return ["outcome": .string(end.outcome.rawValue), "during": .string(end.during.rawValue),
                    "engine": .string(end.provider?.rawValue ?? "on_device")]
        case let .callPressIgnored(replaced): return ["replaced": .string(replaced.rawValue)]
        case let .dictationSoundLate(delay): return ["delay_ms": .int(delay), "pill_shown": .bool(true)]
        case let .onDeviceSpeech(use, engine, failure, lastWordsMissing):
            var p: [String: Analytics.Value] = ["use": .string(use.rawValue), "outcome": .string(failure == nil ? "done" : "failed")]
            p["engine"] = engine.map(Analytics.Value.string)
            p["error"] = failure.map(Analytics.Value.string)
            if lastWordsMissing { p["last_words_missing"] = .bool(true) }
            return p
        case let .speechModelDownload(engine, outcome, seconds):
            var p: [String: Analytics.Value] = ["engine": .string(engine), "seconds": .int(seconds)]
            switch outcome {
            case .installed: p["outcome"] = .string("installed")
            case .cancelled: p["outcome"] = .string("cancelled")
            case let .failed(error): p["outcome"] = .string("failed"); p["error"] = .string(error)
            }
            return p
        case let .voiceNotePlayed(failure):
            guard let failure else { return ["outcome": .string("played")] }
            return ["outcome": .string("failed"), "error": .string(failure.rawValue)]
        case let .filePreviewOpened(kind, failure):
            var p: [String: Analytics.Value] = ["kind": .string(kind.rawValue),
                                                "outcome": .string(failure == nil ? "opened" : "failed")]
            p["error"] = failure.map { .string($0.rawValue) }
            return p
        case let .screenViewed(screen), let .remoteScreenPaused(screen): return ["screen": .string(screen.rawValue)]
        case let .draftFilesRestoreFailed(files): return ["files": .int(files)]
        case let .composerFilesPasted(from, files, failure):
            var p: [String: Analytics.Value] = ["from": .string(from.rawValue), "files": .int(files),
                                                "outcome": .string(failure == nil ? "attached" : "failed")]
            p["error"] = failure.map { .string($0.rawValue) }
            return p
        case let .artifactBoxToggled(open, by, draft):
            return ["open": .bool(open), "by": .string(by.rawValue), "draft": .bool(draft)]
        case let .composerCameraClosed(outcome, lens):
            var p: [String: Analytics.Value] = ["outcome": .string(outcome.name), "lens": .string(lens.rawValue)]
            p["error"] = outcome.failure.map { .string($0.rawValue) }
            return p
        case let .shareSent(share):
            var p: [String: Analytics.Value] = ["outcome": .string(share.outcome.rawValue), "files": .int(share.files),
                                                "text": .bool(share.text), "recent": .bool(share.recent)]
            p["error"] = share.error.map { .string($0.rawValue) }
            return p
        }
    }
}
