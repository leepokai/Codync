//! `track`: the app-level events the desktop app and terminal UI report. Only the catalog's
//! events and values get through (docs/reference/analytics-events.md): the host reads the body
//! into these types and builds the properties from them, so no client text can slip in.

use super::{Event, EventStamp, prepare_with_stamp};
use crate::hub::Hub;
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A `track` body: which app reports, and what.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// Older desktop builds don't say.
    #[serde(default)]
    pub app: App,
    #[serde(flatten)]
    pub event: Reported,
}

/// The computer's app that reports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum App {
    #[default]
    Desktop,
    Tui,
    /// A `codync-host` command at a terminal (`network setup`).
    Cli,
    /// One of Codync's MCP servers an agent runs (`codync-host mcp`).
    Mcp,
    #[serde(other)]
    Other,
}

/// What `track` accepts, each with exactly its catalog properties; other keys are dropped.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Reported {
    DevServerAction {
        action: DevServerAction,
    },
    AppOpened {
        /// Opened by the login item (desktop).
        #[serde(skip_serializing_if = "Option::is_none")]
        at_login: Option<bool>,
    },
    WindowOpened,
    /// The desktop app's full Quit (Quit Codync, ⌘Q), which stops the host with it.
    AppQuit {
        outcome: QuitOutcome,
    },
    /// `codync-host login` failed: the host's start at login couldn't follow the app's Open at login.
    HostLoginStartFailed {
        /// What it was being set to.
        on: bool,
    },
    /// A `PageUp` in the desktop message box found `.chat-view` keyboard-scrollable.
    ComposerPageupScrolledChat,
    /// A message box's saved draft came back without some of its files: their kept copies were gone or unreadable.
    DraftFilesRestoreFailed {
        /// How many of its files were left out (0: the whole store of kept files couldn't be read).
        files: u32,
    },
    ThreadRetryBlocked {
        stage: ThreadRetryStage,
        reason: ThreadRetryBlock,
    },
    TuiLegacyToastSuppressed,
    TuiCatchUpToastSuppressed,
    TuiNotificationHelloRetried {
        notification_support_known: bool,
    },
    TuiStaleToastSuppressed,
    TuiLibraryRestoreDetected,
    LibraryTitleRevisionRegressed,
    ArtifactOfflineExportUsed,
    ThreadSendRetainedAfterCursor,
    ThreadSendReplySupersededByRemoval,
    ThreadRecallSettledPendingSend,
    ThreadRecallRecoveredAfterReconnect,
    TuiParkedThreadDraftRetainedAfterRestore,
    TuiRestoredThreadDraftDeliveryBlocked,
    RestoredThreadDraftDeliveryBlocked,
    MovedThreadEditOpened,
    OnboardingCompleted {
        #[serde(skip_serializing_if = "Option::is_none")]
        signed_in: Option<bool>,
    },
    ComputerAccessFinished {
        /// Screen recording and control granted.
        ready: bool,
        onboarding: bool,
    },
    ComputerAccessResumed {
        page: AccessPage,
        /// Its permission was granted meanwhile, so setup moved on to the next page.
        advanced: bool,
    },
    SignInStarted {
        provider: Provider,
    },
    SignInFailed {
        provider: Provider,
        reason: SignInFailure,
        /// What an `error` ran into.
        #[serde(skip_serializing_if = "Option::is_none")]
        cause: Option<SignInCause>,
    },
    SignedIn {
        #[serde(skip_serializing_if = "Option::is_none")]
        provider: Option<Provider>,
    },
    SignedOut,
    ContinuedWithoutAccount,
    StarPromptAnswered {
        ask: Ask,
        starred: bool,
    },
    LinkOpened {
        link: Link,
    },
    ScreenViewed {
        screen: Screen,
    },
    /// A computer's screen stopped streaming after a while with nobody touching the app (desktop): the bot details'
    /// picture (`bot_computer`) or the full viewer (`remote_screen`).
    RemoteScreenPaused {
        screen: Screen,
    },
    /// A picture opened full size (desktop).
    ImagePreviewOpened,
    ImagePreviewAction {
        action: ImageAction,
        from: ImageFrom,
        outcome: ImageOutcome,
        /// Why a copy or download failed.
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<ImageFailure>,
    },
    /// A connector's detail sheet opened; nothing connects until Connect.
    ConnectorDetailOpened {
        from: ConnectorFrom,
        state: ConnectorState,
    },
    /// Connect tapped on a connector's detail sheet: `step` says what the tap did.
    ConnectorConnectTapped {
        from: ConnectorFrom,
        step: ConnectStep,
    },
    /// How a Connect ended; `error` only when it failed.
    ConnectorConnectFinished {
        from: ConnectorFrom,
        outcome: ConnectOutcome,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<ConnectFailure>,
    },
    /// Find in a conversation opened (desktop ⌘F, terminal `/` or ^f).
    ConversationFindOpened,
    ConversationFindSearched {
        /// Whether the search found anything; never the text searched for.
        found: bool,
    },
    /// A quote in a bubble was opened (desktop click, terminal `q`).
    QuoteOpened {
        /// Whether the quoted message was among the loaded ones and came into view.
        found: bool,
    },
    /// A member's line in a group about a task it started there was opened (desktop click).
    GroupTaskOpened {
        /// Whether the task was still in the member's work and its thread opened (else the member's chat did).
        found: bool,
    },
    /// The way into two bots' conversation was clicked in the desktop app.
    ConversationOpened {
        from: ConversationFrom,
        /// Whether the conversation was still there and opened.
        found: bool,
    },
    /// A routine's line in the chat was opened (desktop click).
    RoutineNoticeOpened {
        /// How many runs the line stands for.
        count: u32,
    },
    /// A chat's `Planning · …` notice opened its plan thread (desktop click).
    PlanNoticeOpened {
        /// Whether it opened as a tab of the panel beside the chat (else on Threads: it had left the bot's work).
        panel: bool,
    },
    /// A row of a task that needs the user was opened (desktop click, phone tap, terminal Return).
    NeedsYouOpened {
        target: NeedsYouTarget,
    },
    /// A row of a bot's threads outside its seats was opened (desktop click, terminal Return).
    OutsideThreadOpened {
        kind: OutsideThread,
    },
    VoiceCallStarted {
        engine: Engine,
    },
    VoiceCallQuality {
        engine: Engine,
        /// Milliseconds until the engine was ready; left out when it never was.
        #[serde(skip_serializing_if = "Option::is_none")]
        ready_ms: Option<u64>,
        reconnects: u32,
        stuck: VoiceStuck,
        failure: VoiceFailure,
        /// Gemini's Google Search was on for this engine (the computer confirmed it); left out when it wasn't.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        google_search: bool,
        /// Answers that came with Google's search suggestions; sent only with `google_search`. Never the query.
        #[serde(skip_serializing_if = "Option::is_none")]
        searches: Option<u32>,
    },
    WindowRecovery {
        outcome: WindowRecoveryOutcome,
    },
    /// The desktop chat window sat at its minimum with its page below the floor (#476, #1268); once per run.
    ChatWindowPageShort,
    SshStepAfterDisconnect,
    SshConnectProblem {
        problem: SshProblem,
    },
    SshKexGap {
        reason: SshKexGap,
    },
    SetupTerminalFailed {
        reason: SetupTerminalFailure,
    },
    ComputerHeadingTapped {
        target: ComputerHeadingTarget,
    },
    ReachAccountAnswered {
        outcome: ReachOutcome,
        /// Why adding the computer failed.
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<ClaimFailure>,
    },
    JoinOfferAnswered {
        outcome: JoinOutcome,
    },
    CloudKeySaved {
        outcome: CloudKeyOutcome,
        /// Older desktop builds don't say.
        #[serde(default)]
        provider: CloudProvider,
    },
    CloudComputerCreated {
        outcome: CloudCreateOutcome,
        provider: CloudProvider,
    },
    CloudOfferOpened {
        provider: CloudProvider,
    },
    CloudComputerRenamed {
        outcome: CloudRenameOutcome,
    },
    CloudComputerDeleted {
        outcome: CloudDeleteOutcome,
        provider: CloudProvider,
    },
    CloudKeyRemoved {
        outcome: CloudKeyRemoveOutcome,
        provider: CloudProvider,
    },
    CloudComputerImported {
        outcome: CloudImportOutcome,
        provider: CloudProvider,
    },
    CloudBotsMoved {
        outcome: CloudMoveOutcome,
    },
    CloudSnapshotsDeleted {
        outcome: CloudDeleteOutcome,
        provider: CloudProvider,
    },
    VoiceNotePlayed {
        outcome: VoiceNoteOutcome,
        /// Which step broke, when it failed.
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<VoiceNoteFailure>,
    },
    /// Dictation's open microphone took long to deliver its first sound. `pill_shown`: the recording pill already ran, so
    /// what was said meanwhile was lost.
    DictationSoundLate {
        delay_ms: u64,
        pill_shown: bool,
    },
    FilePreviewOpened {
        kind: PreviewKind,
        outcome: PreviewOutcome,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<PreviewFailure>,
    },
    /// `ask`: which invitation (1 for the first); older clients don't say.
    KofiInviteShown {
        #[serde(skip_serializing_if = "Option::is_none")]
        ask: Option<u8>,
    },
    KofiInviteAnswered {
        #[serde(skip_serializing_if = "Option::is_none")]
        ask: Option<u8>,
        opened: bool,
    },
    /// `confirmed`: the user went on to keep both memories on; false, they kept one.
    MemoryBothOnAnswered {
        confirmed: bool,
    },
    WhatsNewShown,
    IslandCompositionReset,
    IslandStaleAwayReplyBlocked,
    IslandReplayedCompletionConfirmed,
    IslandQueuedReplyExpired,
    IslandRemovedCompletionDiscarded,
    IslandBufferedHideCompletionDiscarded,
    IslandDirectFailureRetained,
    IslandRemovedDirectFailureDiscarded,
    StaleBotRemovedAfterDeletion,
    /// A message's right-click or hover Copy on the desktop copied the text selected in it or the whole message
    /// (`selection` is new in 2.57.3: before #758's fix, Copy ignored the selection).
    MessageCopied {
        part: CopiedPart,
    },
    /// `codync-host network setup` for one agent: what it did to that agent's config.
    NetworkSetup {
        agent: codync_network::AgentKind,
        outcome: SetupOutcome,
        /// What refused, when it failed.
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<SetupFailure>,
    },
    /// A Codync tool call the host got but never answered (#1117): its server told the agent it may have been done.
    ToolCallUnanswered {
        server: crate::mcp::Server,
    },
    /// The desktop's details panel: split into two panes (`on`) or joined.
    PanelSplit {
        on: bool,
    },
    /// The desktop's details panel: over the conversation (`on`) or restored.
    PanelMaximized {
        on: bool,
    },
    /// A page opened in the details panel's Browser tab.
    PreviewOpened {
        from: PreviewFrom,
    },
    /// A plan thread's plan shown in its panel tab: the version shown.
    PlanViewed {
        version: u32,
    },
    /// A plan thread's `v<n>` button or `Plan saved` row opened its plan as a tab of the bot's panel, or found no tab
    /// for it (`no_tab`: before 2.59.0 it showed the empty view chooser).
    PlanTabOpened {
        outcome: PlanTabOutcome,
    },
    /// Group by computer or Group by status switched on a desktop list.
    ListLayoutChanged {
        list: ListName,
        option: ListOption,
        on: bool,
    },
    /// A folded Threads heading showed a coral mark (once per app session): whose thread gave it (`user` | `bot`)
    /// and whether *Show bot threads' status* was on. `bot` with it off is the folded-heading bug fixed in 2.56.2 (always 0).
    ThreadsHeadingMark {
        source: ThreadSource,
        bot_status: bool,
    },
    /// A desktop reply showed a `**` as it is, outside code (once per app session): a bold that failed to pair up.
    /// Bold opening on a code span (`**`x` text**`) did, fixed in 2.58.3.
    MarkdownMarkerShown,
    /// A bot dragged on the desktop's Bots list was dropped on another computer's row, which it can't join.
    /// `grouped: false` is the merged-list bug fixed in 2.56.2 (Group by computer off kept computers apart): it stays at 0.
    BotDragRefused {
        grouped: bool,
    },
    /// A computer refused the desktop's encrypted channel (its Codync Cloud computer) for a version.
    ChannelVersionRefused {
        needs: VersionNeeds,
    },
    /// A change waited over 5 s for the desktop window to take it in (once per run): the window can't keep up, or hung.
    /// Bots writing faster than it drew left it answering nothing until 2.64.0. A connection's catch-up and a sleep
    /// don't count from 2.65.0, which adds `catch_up`: the change came in while a catch-up was still being taken in.
    WindowFellBehind {
        seconds: u32,
        /// Left out by desktop apps before 2.65.0, which counted catch-ups and sleeps too.
        #[serde(skip_serializing_if = "Option::is_none")]
        catch_up: Option<bool>,
    },
    /// The Bots list's Hidden section was unfolded (`open`) or folded, on this device.
    HiddenSectionToggled {
        open: bool,
    },
    /// A hidden bot was shown in the Bots list again: from its row's menu in the Hidden section (`list`) or the
    /// terminal's command palette (`palette`).
    BotUnhidden {
        source: UnhideSource,
    },
    /// A desktop app or terminal UI picked how much it notifies (`off`, `all`, `important`, `needed`).
    NotificationLevelSet {
        level: LevelPick,
    },
    /// The message box took a picked skill out whole: its chip, or Backspace at the end of a skill's `/<id>` word.
    /// Where it stood (`start` | `text`); never which skill.
    SkillChipRemoved {
        place: ChipPlace,
    },
    /// A sent message that starts with a `/command` found no bot to read its commands from: its bubble drew them as
    /// plain text. Where the bubble was (`chat` | `thread`); never the text.
    CommandBubbleUnresolved {
        r#where: BubblePlace,
    },
    DesktopNotificationOpened {
        kind: AlertKind,
    },
    /// Windows settings turned the desktop's toasts off, so one wasn't shown (once per run and HRESULT); its Settings
    /// says so. Each one went to error tracking as a `NotificationFailed` until 2.65.0.
    NotificationsBlocked {
        hresult: BlockedHresult,
    },
    /// Settings → Chat → Show routine runs was switched on this device: off hides routines' run lines in the chats.
    RoutineRunsShown {
        on: bool,
    },
    /// A bot's fallbacks (or its threads') were put in another order in its settings form: how.
    FallbackReordered {
        via: ReorderVia,
    },
    /// The Plan command was picked in a chat whose bot has no plan mode here (`planUnavailable`): why (the host's
    /// `reason`) and where it was picked (`menu`); never the folder or the text.
    PlanUnavailable {
        reason: PlanReason,
        at: PlanPickedAt,
    },
}

// Value lists. A value a newer client adds arrives as `other` instead of being refused.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadRetryStage {
    Upload,
    Send,
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadRetryBlock {
    UnsupportedHost,
    Refused,
    ConnectionUnavailable,
    #[serde(other)]
    Other,
}

/// Which alert a desktop notification showed (`remote::push::AlertKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    Done,
    NeedsInput,
    Failed,
    #[serde(other)]
    Other,
}

/// The HRESULT of a toast Windows settings blocked: `WPN_E_NOTIFICATION_DISABLED` or `WPN_E_NOTIFICATION_TYPE_DISABLED`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockedHresult {
    #[serde(rename = "0x803E0111")]
    NotificationDisabled,
    #[serde(rename = "0x803E0114")]
    NotificationTypeDisabled,
    #[serde(other, rename = "other")]
    Other,
}

/// What a computer's notifications were set to (`Reported::NotificationLevelSet`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LevelPick {
    Off,
    All,
    Important,
    Needed,
}

/// Where a hidden bot was shown again from (`Reported::BotUnhidden`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnhideSource {
    List,
    Palette,
    #[serde(other)]
    Other,
}

/// Where a removed skill chip stood in the message box (`market::SkillPlace`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChipPlace {
    Start,
    Text,
    #[serde(other)]
    Other,
}

/// How a list was put in another order (`Reported::FallbackReordered`): a row dragged, stepped with the keyboard, or
/// moved with a screen reader's action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReorderVia {
    Drag,
    Keyboard,
    Accessibility,
    #[serde(other)]
    Other,
}

/// Why a bot has no plan mode here (`Reported::PlanUnavailable`; the host's `sandbox::Why`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanReason {
    Agent,
    Computer,
    TempFolder,
    AgentFolder,
    DataFolder,
    #[serde(other)]
    Other,
}

/// Where a client found plan mode unavailable (`Reported::PlanUnavailable`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanPickedAt {
    /// The composer's + menu (the phones).
    Menu,
    /// The `/` list's Plan, or a bare `/plan` sent.
    Command,
    #[serde(other)]
    Other,
}

/// Where a message's bubble was drawn (`Reported::CommandBubbleUnresolved`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BubblePlace {
    Chat,
    Thread,
    #[serde(other)]
    Other,
}

/// What came of a desktop window whose page crashed: it loaded again, or crashed too often and stays down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowRecoveryOutcome {
    Reloaded,
    GaveUp,
    #[serde(other)]
    Other,
}

/// What a tap on a computer's heading did; the desktop sends only Reconnect (an offline computer tried again at once).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComputerHeadingTarget {
    Reconnect,
    #[serde(other)]
    Other,
}

/// Why an SSH computer isn't connected: it doesn't answer, a computer that had the host no longer runs it, or it never had it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SshProblem {
    Unreachable,
    HostMissing,
    NotInstalled,
    #[serde(other)]
    Other,
}

/// Why an SSH sign-in names no post-quantum key exchange: the computer's ssh has none, or didn't say which it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SshKexGap {
    Unsupported,
    Unanswered,
    #[serde(other)]
    Other,
}

/// Why an agent's install or sign-in terminal gave up: no answer to its start, the computer refused it, the computer's
/// Codync is too old for it, 30 s of failed reattaching while reachable, or the computer no longer has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupTerminalFailure {
    Start,
    Refused,
    OutdatedHost,
    Reconnect,
    Gone,
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Apple,
    Google,
    Github,
    Hosted,
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignInFailure {
    Cancelled,
    Timeout,
    Verification,
    Error,
    #[serde(other)]
    Other,
}

/// What a sign-in that ended in `error` ran into, the same on every client (docs/reference/analytics-events.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignInCause {
    /// This build has no sign-in set up.
    NotConfigured,
    /// Sign-in hadn't finished loading.
    NotReady,
    /// Clerk couldn't be reached, or something else answered.
    Network,
    /// Clerk answered with an error.
    Refused,
    /// The provider's page or the system's sign-in sheet reported an error.
    Provider,
    #[serde(other)]
    Other,
}

/// A page of the desktop's computer access setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessPage {
    Helper,
    Capture,
    Input,
    Portal,
    Control,
    Star,
    #[serde(other)]
    Other,
}

/// Which time the GitHub star sheet asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    First,
    Second,
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    Github,
    Docs,
    Issues,
    Discord,
    AppStore,
    Demo,
    Tailscale,
    Privacy,
    Support,
    InstallCommand,
    WhatsNewFilm,
    /// A thread's pull request, from its header or its row's menu.
    PullRequest,
    /// A web or mail link in a chat reply's Markdown.
    Markdown,
    #[serde(other)]
    Other,
}

/// What was done in the full-size picture viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageAction {
    Zoom,
    CopyImage,
    CopyName,
    Download,
    #[serde(other)]
    Other,
}

/// Where it was done: inside the full-size viewer, or from a picture's menu in a chat or the Library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFrom {
    Viewer,
    Menu,
    #[serde(other)]
    Other,
}

/// Where a connector's detail sheet was opened: Extensions' catalog, or a connection request in a chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorFrom {
    Extensions,
    Chat,
    #[serde(other)]
    Other,
}

/// What a connector's detail sheet showed as it opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorState {
    NotConnected,
    Connected,
    NeedsSignIn,
    NeedsRuntime,
    #[serde(other)]
    Other,
}

/// What a Connect tap did: showed the way to run and keys to fill in, installed, or started the sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectStep {
    Setup,
    Install,
    SignIn,
    #[serde(other)]
    Other,
}

/// How a Connect ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectOutcome {
    Connected,
    /// The sign-in was cancelled; the sheet stays as it was.
    Cancelled,
    Failed,
    #[serde(other)]
    Other,
}

/// Which step of a Connect failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectFailure {
    Install,
    SignIn,
    Verify,
    #[serde(other)]
    Other,
}

/// How a picture action ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageOutcome {
    Done,
    Failed,
    #[serde(other)]
    Other,
}

/// Why a picture copy or download failed: its bytes weren't there, couldn't be converted, the clipboard refused them, or the transfer broke.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFailure {
    Unavailable,
    Convert,
    Clipboard,
    Transfer,
    #[serde(other)]
    Other,
}

/// One screen, sheet or tab, named the same on every client that has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[expect(clippy::enum_variant_names, reason = "the catalog names the remote screen `remote_screen`")]
pub enum Screen {
    Bots,
    State,
    Chat,
    Trace,
    BotDetails,
    BotComputer,
    /// The details panel's Browser tab (desktop).
    BotBrowser,
    Memory,
    Routines,
    Marketplace,
    Settings,
    Computers,
    Usage,
    Account,
    Pairing,
    VoiceSettings,
    RemoteScreen,
    ComputerAccess,
    Help,
    Library,
    Artifact,
    Network,
    /// A background thread's details.
    Thread,
    /// Every bot's work on one page.
    AllWork,
    /// A thread's Usage, from its header's plan usage ring.
    ThreadUsage,
    #[serde(other)]
    Other,
}

/// Where the Browser tab's page came from: an address typed, or one of the bot's dev servers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewFrom {
    Address,
    DevServer,
    #[serde(other)]
    Other,
}

/// Whether a plan opened as a tab of its bot's panel (`Reported::PlanTabOpened`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanTabOutcome {
    Shown,
    NoTab,
    #[serde(other)]
    Other,
}

/// What a message's Copy copied: the text selected in it, or the whole message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopiedPart {
    Selection,
    Whole,
    #[serde(other)]
    Other,
}

/// Who started the thread behind a folded heading's mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadSource {
    User,
    Bot,
    #[serde(other)]
    Other,
}

/// The desktop list whose layout changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListName {
    Bots,
    Threads,
    #[serde(other)]
    Other,
}

/// Which of a list's layout choices changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListOption {
    Bot,
    Computer,
    Status,
    Activity,
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    OnDevice,
    Openai,
    Gemini,
    Cloud,
    #[serde(other)]
    Other,
}

/// The first phase of a call's engine that lasted too long.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceStuck {
    None,
    Connecting,
    Reconnecting,
    Speaking,
    #[serde(other)]
    Other,
}

/// Why a call's engine gave up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceFailure {
    None,
    Microphone,
    Connection,
    Provider,
    #[serde(other)]
    Other,
}

/// How the ask before Reach from anywhere turns on ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReachOutcome {
    Added,
    OwnRelay,
    Cancelled,
    Failed,
    #[serde(other)]
    Other,
}

/// How the ask to add this computer to the signed-in account ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinOutcome {
    Added,
    KeptOut,
    Failed,
    #[serde(other)]
    Other,
}

/// How giving Codync Cloud a provider's key ended: kept, turned down (the user was told what to fix), or failed otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudKeyOutcome {
    Saved,
    Refused,
    Failed,
    #[serde(other)]
    Other,
}

/// How creating a Codync Cloud computer ended: created, turned down (over the limit, or the provider refused the key or
/// the plan, and the user was told what to fix), or failed otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudCreateOutcome {
    Created,
    Refused,
    Failed,
    #[serde(other)]
    Other,
}

/// How adding a machine from the provider account ended: added, turned down by the cloud with what to fix (the
/// account's limit, the key), or failed otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudImportOutcome {
    Imported,
    Refused,
    Failed,
    #[serde(other)]
    Other,
}

/// How moving the bots of the host an added machine ran before went: moved, or which side failed (the old host's
/// export, which leaves its data where it was, or the import into Codync's host).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudMoveOutcome {
    Moved,
    /// Some of the bots or group chats didn't import: the rest moved and the export stays.
    Partial,
    ExportFailed,
    ImportFailed,
    #[serde(other)]
    Other,
}

/// How renaming a Codync Cloud computer ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudRenameOutcome {
    Renamed,
    Failed,
    #[serde(other)]
    Other,
}

/// How deleting a Codync Cloud computer, or its snapshots, ended: deleted, turned down by the cloud (`409`: its snapshots
/// while it sleeps), or failed otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudDeleteOutcome {
    Deleted,
    Refused,
    Failed,
    #[serde(other)]
    Other,
}

/// How removing a cloud provider's key from Codync Cloud ended: removed, turned down by the cloud (`409`: a computer
/// still runs on that provider), or failed otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudKeyRemoveOutcome {
    Removed,
    Refused,
    Failed,
    #[serde(other)]
    Other,
}

/// The cloud provider a Codync Cloud key or computer is for (the cloud's id for it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudProvider {
    Boat,
    Instabox,
    E2b,
    #[default]
    #[serde(other)]
    Other,
}

/// What `network setup` did for an agent: wrote its MCP server or hooks (`added`), found them as
/// they should be (`current`), left a `codync` server that isn't this host's (`foreign`), took
/// them out (`removed`), or couldn't (`failed`: the agent's CLI or file refused).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupOutcome {
    Added,
    Current,
    Foreign,
    Removed,
    Failed,
    #[serde(other)]
    Other,
}

/// Why `network setup` failed for an agent: a config file it can't read or edit (one with comments,
/// say), the agent's CLI refusing or not starting, or a file it couldn't write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupFailure {
    UnreadableConfig,
    CliRefused,
    CliMissing,
    Write,
    #[serde(other)]
    Other,
}

/// Which kind of thread outside a bot's seats a row opened (`outside_thread_opened`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutsideThread {
    /// A task's thread that takes no seat: one the user or an outside app started.
    Thread,
    /// A group chat: the row opens its group.
    Reply,
    /// The row a thread's question left in the bot's chat: it opens that thread.
    Question,
    #[serde(other)]
    Other,
}

/// Where a bot conversation was opened from (`conversation_opened`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationFrom {
    /// The row about a request in a bot's chat.
    Row,
    /// Its line in the bot's work.
    Work,
    #[serde(other)]
    Other,
}

/// What opening a row of a task that needs the user showed (`needs_you_opened`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NeedsYouTarget {
    /// Its thread, where the card it waits on shows.
    Thread,
    /// The bot's chat at its card (a task with no thread).
    Card,
    /// The bot's chat, with no card there to show: the row led nowhere (fixed in 2.58.1).
    NoCard,
    #[serde(other)]
    Other,
}

/// Which side has to update after a refused handshake.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionNeeds {
    Host,
    App,
    #[serde(other)]
    Other,
}

/// What the apps do with a dev server on their own (the host's methods report the rest).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DevServerAction {
    Open,
    Copy,
    #[serde(other)]
    Other,
}

/// Whether a voice note started from its beginning, or couldn't play.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceNoteOutcome {
    Played,
    Failed,
    #[serde(other)]
    Other,
}

/// Which step of a voice note's play failed: fetching or opening it, or starting it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceNoteFailure {
    Load,
    Playback,
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewKind {
    Pdf,
    Text,
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewOutcome {
    Opened,
    Failed,
    #[serde(other)]
    Other,
}

/// Why a preview failed: the file didn't arrive whole, or its content can't be shown (damaged, locked, not UTF-8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewFailure {
    Load,
    Content,
    #[serde(other)]
    Other,
}

/// How a full Quit ended (`Reported::AppQuit`): sent before the host stops, so a host that did stop sends
/// nothing more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuitOutcome {
    /// The person confirmed; the host is stopping.
    Quit,
    /// The person kept Codync open at the prompt.
    Canceled,
    /// The host couldn't be stopped: it keeps running.
    StopFailed,
    #[serde(other)]
    Other,
}

/// Why a computer couldn't be added to the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimFailure {
    Unreachable,
    Refused,
    Host,
    #[serde(other)]
    Other,
}

impl Track {
    /// The body to send for `event`, as `app` (what the terminal UI posts).
    pub fn body(app: App, event: Reported) -> Value {
        serde_json::to_value(Self { app, event }).expect("plain enums and booleans always serialize")
    }
}

/// `track`: an event the computer's own app reports (app opened, signed in, …).
pub fn track(hub: &Hub, b: &Value) -> Result<()> {
    let (event, properties) = read(b)?;
    let stamp = if event == Event::IslandBufferedHideCompletionDiscarded
        && properties.get("app").and_then(Value::as_str) == Some("desktop")
    {
        b.get("report").map(read_stamp).transpose()?
    } else {
        None
    };
    if let Some(pending) = prepare_with_stamp(hub, event, properties, stamp) {
        pending.send();
    }
    Ok(())
}

#[derive(Deserialize)]
struct ReportMetadata {
    uuid: String,
    timestamp: String,
}

fn read_stamp(b: &Value) -> Result<EventStamp> {
    let report = ReportMetadata::deserialize(b).context("invalid report metadata")?;
    let uuid = uuid::Uuid::parse_str(&report.uuid).context("invalid report UUID")?;
    let timestamp =
        chrono::DateTime::parse_from_rfc3339(&report.timestamp).context("invalid report timestamp")?.to_utc();
    Ok(EventStamp { uuid, timestamp })
}

/// The event and its properties, rebuilt from the typed body.
fn read(b: &Value) -> Result<(Event, Map<String, Value>)> {
    let track = Track::deserialize(b).context("unknown event")?;
    let Value::Object(mut p) = serde_json::to_value(&track)? else { anyhow::bail!("unknown event") };
    let event = Event::deserialize(p.remove("event").unwrap_or_default()).context("unknown event")?;
    Ok((event, p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read_json(b: &Value) -> Option<(Event, Value)> {
        read(b).ok().map(|(e, p)| (e, Value::Object(p)))
    }

    #[test]
    fn a_blocked_thread_retry_reports_only_its_stage_and_reason() {
        let b = json!({"event": "thread_retry_blocked", "app": "tui", "stage": "upload", "reason": "refused",
            "text": "draft text", "name": "draft file", "expectedThreadId": "thread"});
        assert_eq!(
            read_json(&b),
            Some((Event::ThreadRetryBlocked, json!({"app": "tui", "stage": "upload", "reason": "refused"})))
        );
        let disconnected = json!({"event": "thread_retry_blocked", "app": "tui", "stage": "send",
            "reason": "connection_unavailable", "text": "draft text", "name": "draft file"});
        assert_eq!(
            read_json(&disconnected),
            Some((
                Event::ThreadRetryBlocked,
                json!({"app": "tui", "stage": "send", "reason": "connection_unavailable"}),
            ))
        );
        let events = crate::analytics::tests::queued(|hub| {
            hub.analytics.set_enabled(&hub.store, false).unwrap();
            track(hub, &b).unwrap();
        });
        assert_eq!(events, [] as [Value; 0]);
    }

    #[test]
    fn recovering_thread_drafts_reports_no_draft_data() {
        for (name, event, app) in [
            ("thread_recall_settled_pending_send", Event::ThreadRecallSettledPendingSend, "tui"),
            ("thread_recall_recovered_after_reconnect", Event::ThreadRecallRecoveredAfterReconnect, "tui"),
            ("tui_parked_thread_draft_retained_after_restore", Event::TuiParkedThreadDraftRetainedAfterRestore, "tui"),
            ("tui_restored_thread_draft_delivery_blocked", Event::TuiRestoredThreadDraftDeliveryBlocked, "tui"),
            ("restored_thread_draft_delivery_blocked", Event::RestoredThreadDraftDeliveryBlocked, "desktop"),
            ("moved_thread_edit_opened", Event::MovedThreadEditOpened, "desktop"),
        ] {
            let body = json!({"event": name, "app": app,
                "text": "draft", "attachments": ["local file"], "threadId": "thread"});
            assert_eq!(read_json(&body), Some((event, json!({"app": app}))));
        }
    }

    #[test]
    fn library_recovery_reports_no_artifact_data() {
        for (name, event, app) in [
            ("tui_library_restore_detected", Event::TuiLibraryRestoreDetected, "tui"),
            ("library_title_revision_regressed", Event::LibraryTitleRevisionRegressed, "tui"),
            ("library_title_revision_regressed", Event::LibraryTitleRevisionRegressed, "desktop"),
            ("artifact_offline_export_used", Event::ArtifactOfflineExportUsed, "tui"),
            ("artifact_offline_export_used", Event::ArtifactOfflineExportUsed, "desktop"),
        ] {
            let body = json!({"event": name, "app": app, "title": "Artifact", "rev": 30,
                "botId": "bot", "artifactId": "artifact", "path": "/file.html", "html": "report"});
            assert_eq!(read_json(&body), Some((event, json!({"app": app}))));
        }
    }

    #[test]
    fn offline_artifact_export_keeps_the_standard_terminal_properties() {
        let reports = crate::analytics::tests::queued(|hub| {
            track(hub, &Track::body(App::Tui, Reported::ArtifactOfflineExportUsed)).unwrap();
        });
        let event = &reports[0];
        assert_eq!(event["event"], "artifact_offline_export_used");
        assert_eq!(event["properties"]["app"], "tui");
        assert_eq!(event["properties"]["$os"], std::env::consts::OS);
        assert_eq!(event["properties"]["app_version"], env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn stale_island_reply_reports_no_properties_and_respects_opt_out() {
        let body = json!({"event": "island_stale_away_reply_blocked", "app": "desktop"});
        assert_eq!(read_json(&body), Some((Event::IslandStaleAwayReplyBlocked, json!({"app": "desktop"}))));
        let events = crate::analytics::tests::queued(|hub| {
            hub.analytics.set_enabled(&hub.store, false).unwrap();
            track(hub, &body).unwrap();
        });
        assert_eq!(events, Vec::<Value>::new());
    }

    #[test]
    fn an_island_retry_preserves_report_metadata_outside_properties() {
        let body = json!({
            "event": "island_buffered_hide_completion_discarded",
            "app": "desktop",
            "report": {
                "uuid": "36ad250e-3df9-48fd-939e-46c5b1b2f328",
                "timestamp": "2026-12-14T23:59:59.123Z",
                "text": "not a property",
            },
        });
        assert_eq!(read_json(&body), Some((Event::IslandBufferedHideCompletionDiscarded, json!({"app": "desktop"}))));
        let events = crate::analytics::tests::queued(|hub| {
            track(hub, &body).unwrap();
            track(hub, &body).unwrap();
            hub.analytics.set_enabled(&hub.store, false).unwrap();
            track(hub, &body).unwrap();
        });
        assert_eq!(events.len(), 2, "the opted-out report did not reach the host queue");
        for event in events {
            assert_eq!(event["event"], body["event"]);
            assert_eq!(event["distinct_id"], "h");
            assert_eq!(event["uuid"], body["report"]["uuid"]);
            assert_eq!(event["timestamp"], body["report"]["timestamp"]);
            for key in ["report", "uuid", "timestamp", "text"] {
                assert!(event["properties"].get(key).is_none(), "{key} is not an event property");
            }
        }
    }

    #[test]
    fn malformed_report_metadata_is_refused_instead_of_getting_a_new_stamp() {
        let events = crate::analytics::tests::queued(|hub| {
            for report in [
                json!({"uuid": 123, "timestamp": "2026-12-14T23:59:59.123Z"}),
                json!({"uuid": "not a UUID", "timestamp": "2026-12-14T23:59:59.123Z"}),
                json!({"uuid": "36ad250e-3df9-48fd-939e-46c5b1b2f328", "timestamp": "not a date"}),
                json!({"uuid": "36ad250e-3df9-48fd-939e-46c5b1b2f328"}),
            ] {
                assert!(
                    track(hub, &json!({"event": "island_buffered_hide_completion_discarded", "report": report}))
                        .is_err()
                );
            }
        });
        assert_eq!(events, Vec::<Value>::new());
    }

    #[test]
    fn other_events_ignore_supplied_report_metadata() {
        let body = json!({"event": "window_opened", "app": "desktop", "report": "unexpected text"});
        let events = crate::analytics::tests::queued(|hub| track(hub, &body).unwrap());
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["event"], body["event"]);
        assert!(events[0]["properties"].get("report").is_none());
    }

    #[test]
    fn desktop_restore_and_island_counters_reach_track_without_content() {
        let names = [
            "thread_send_retained_after_cursor",
            "thread_send_reply_superseded_by_removal",
            "stale_bot_removed_after_deletion",
            "island_queued_reply_expired",
            "island_replayed_completion_confirmed",
            "island_removed_completion_discarded",
            "island_buffered_hide_completion_discarded",
            "island_direct_failure_retained",
            "island_removed_direct_failure_discarded",
        ];
        let events = crate::analytics::tests::queued(|hub| {
            for name in names {
                let body = json!({
                    "event": name, "app": "desktop", "text": "example",
                    "botId": "bot", "entryId": "entry", "timestamp": 123, "extra": "value",
                });
                assert_eq!(read_json(&body).map(|(_, props)| props), Some(json!({"app": "desktop"})));
                track(hub, &body).unwrap();
            }
        });
        assert_eq!(events.iter().map(|event| event["event"].as_str().unwrap()).collect::<Vec<_>>(), names);
        for event in events {
            assert_eq!(event["properties"]["app"], "desktop");
            assert!(event["properties"].get("text").is_none());
        }
    }

    #[test]
    fn an_older_desktop_body_still_counts() {
        assert_eq!(read_json(&json!({"event": "app_opened"})), Some((Event::AppOpened, json!({"app": "desktop"}))));
        assert_eq!(read_json(&json!({"event": "signed_in"})), Some((Event::SignedIn, json!({"app": "desktop"}))));
        assert_eq!(
            read_json(&json!({"event": "onboarding_completed"})),
            Some((Event::OnboardingCompleted, json!({"app": "desktop"})))
        );
        assert_eq!(read_json(&json!({"event": "signed_out"})), Some((Event::SignedOut, json!({"app": "desktop"}))));
    }

    #[test]
    fn only_catalog_events_and_values_get_through() {
        assert!(read(&json!({"event": "message_sent"})).is_err(), "the host reports that one itself");
        assert!(read(&json!({"event": "anything_else"})).is_err());
        assert!(read(&json!({})).is_err());
        assert!(read(&json!({"event": "computer_access_finished", "ready": true})).is_err(), "missing `onboarding`");

        let newer = json!({"event": "screen_viewed", "app": "tui", "screen": "hologram"});
        assert_eq!(read_json(&newer), Some((Event::ScreenViewed, json!({"app": "tui", "screen": "other"}))));
        let unknown_app = json!({"event": "window_opened", "app": "watch"});
        assert_eq!(read_json(&unknown_app), Some((Event::WindowOpened, json!({"app": "other"}))));
        let newer = json!({"event": "cloud_key_removed", "outcome": "expired", "provider": "fly"});
        assert_eq!(
            read_json(&newer),
            Some((Event::CloudKeyRemoved, json!({"app": "desktop", "outcome": "other", "provider": "other"})))
        );
        assert!(read(&json!({"event": "cloud_computer_deleted", "outcome": "deleted"})).is_err(), "missing `provider`");

        // Extra keys, content above all, never reach the event.
        let noisy = json!({"event": "link_opened", "link": "discord", "url": "https://example.com/secret",
            "text": "my prompt", "app": "desktop"});
        let (_, p) = read_json(&noisy).unwrap();
        assert_eq!(p, json!({"app": "desktop", "link": "discord"}));
        let (_, p) = read_json(&json!({"event": "signed_out", "email": "me@example.com"})).unwrap();
        assert_eq!(p, json!({"app": "desktop"}));
    }

    #[test]
    fn every_reported_event_keeps_its_properties() {
        let cases = [
            (json!({"event": "app_opened", "app": "desktop", "at_login": true}), Event::AppOpened),
            (json!({"event": "window_opened", "app": "desktop"}), Event::WindowOpened),
            (json!({"event": "app_quit", "app": "desktop", "outcome": "stop_failed"}), Event::AppQuit),
            (json!({"event": "host_login_start_failed", "app": "desktop", "on": false}), Event::HostLoginStartFailed),
            (json!({"event": "composer_pageup_scrolled_chat", "app": "desktop"}), Event::ComposerPageupScrolledChat),
            (json!({"event": "draft_files_restore_failed", "app": "tui", "files": 2}), Event::DraftFilesRestoreFailed),
            (
                json!({"event": "onboarding_completed", "app": "desktop", "signed_in": false}),
                Event::OnboardingCompleted,
            ),
            (
                json!({"event": "computer_access_finished", "app": "desktop", "ready": true, "onboarding": false}),
                Event::ComputerAccessFinished,
            ),
            (
                json!({"event": "computer_access_resumed", "app": "desktop", "page": "input", "advanced": true}),
                Event::ComputerAccessResumed,
            ),
            (json!({"event": "sign_in_started", "app": "desktop", "provider": "apple"}), Event::SignInStarted),
            (
                json!({"event": "sign_in_failed", "app": "desktop", "provider": "hosted", "reason": "verification"}),
                Event::SignInFailed,
            ),
            (
                json!({"event": "sign_in_failed", "app": "desktop", "provider": "google", "reason": "error", "cause": "network"}),
                Event::SignInFailed,
            ),
            (json!({"event": "signed_in", "app": "desktop", "provider": "google"}), Event::SignedIn),
            (json!({"event": "signed_in", "app": "desktop", "provider": "github"}), Event::SignedIn),
            (json!({"event": "signed_out", "app": "desktop"}), Event::SignedOut),
            (
                json!({"event": "star_prompt_answered", "app": "desktop", "ask": "second", "starred": true}),
                Event::StarPromptAnswered,
            ),
            (json!({"event": "link_opened", "app": "desktop", "link": "install_command"}), Event::LinkOpened),
            (json!({"event": "link_opened", "app": "desktop", "link": "markdown"}), Event::LinkOpened),
            (json!({"event": "dev_server_action", "app": "desktop", "action": "open"}), Event::DevServerAction),
            (json!({"event": "voice_note_played", "app": "desktop", "outcome": "played"}), Event::VoiceNotePlayed),
            (
                json!({"event": "voice_note_played", "app": "desktop", "outcome": "failed", "error": "load"}),
                Event::VoiceNotePlayed,
            ),
            (
                json!({"event": "dictation_sound_late", "app": "desktop", "delay_ms": 900, "pill_shown": false}),
                Event::DictationSoundLate,
            ),
            (
                json!({"event": "file_preview_opened", "app": "desktop", "kind": "pdf", "outcome": "failed", "error": "content"}),
                Event::FilePreviewOpened,
            ),
            (json!({"event": "screen_viewed", "app": "tui", "screen": "bot_details"}), Event::ScreenViewed),
            (
                json!({"event": "remote_screen_paused", "app": "desktop", "screen": "bot_computer"}),
                Event::RemoteScreenPaused,
            ),
            (json!({"event": "image_preview_opened", "app": "desktop"}), Event::ImagePreviewOpened),
            (
                json!({"event": "image_preview_action", "app": "desktop", "action": "copy_image", "from": "menu", "outcome": "done"}),
                Event::ImagePreviewAction,
            ),
            (
                json!({"event": "image_preview_action", "app": "desktop", "action": "download", "from": "viewer",
                    "outcome": "failed", "error": "transfer"}),
                Event::ImagePreviewAction,
            ),
            (json!({"event": "conversation_find_opened", "app": "desktop"}), Event::ConversationFindOpened),
            (
                json!({"event": "conversation_find_searched", "app": "desktop", "found": true}),
                Event::ConversationFindSearched,
            ),
            (json!({"event": "quote_opened", "app": "desktop", "found": false}), Event::QuoteOpened),
            (json!({"event": "outside_thread_opened", "app": "desktop", "kind": "reply"}), Event::OutsideThreadOpened),
            (json!({"event": "group_task_opened", "app": "desktop", "found": true}), Event::GroupTaskOpened),
            (
                json!({"event": "conversation_opened", "app": "desktop", "from": "row", "found": true}),
                Event::ConversationOpened,
            ),
            (json!({"event": "routine_notice_opened", "app": "desktop", "count": 13}), Event::RoutineNoticeOpened),
            (json!({"event": "plan_notice_opened", "app": "desktop", "panel": false}), Event::PlanNoticeOpened),
            (json!({"event": "needs_you_opened", "app": "desktop", "target": "no_card"}), Event::NeedsYouOpened),
            (json!({"event": "voice_call_started", "app": "desktop", "engine": "on_device"}), Event::VoiceCallStarted),
            (
                json!({"event": "voice_call_quality", "app": "desktop", "engine": "gemini", "ready_ms": 1200,
                    "reconnects": 1, "stuck": "none", "failure": "none"}),
                Event::VoiceCallQuality,
            ),
            (
                json!({"event": "voice_call_quality", "app": "desktop", "engine": "gemini", "ready_ms": 900,
                    "reconnects": 0, "stuck": "none", "failure": "none", "google_search": true, "searches": 2}),
                Event::VoiceCallQuality,
            ),
            (json!({"event": "window_recovery", "app": "desktop", "outcome": "reloaded"}), Event::WindowRecovery),
            (
                json!({"event": "connector_detail_opened", "app": "desktop", "from": "chat", "state": "needs_runtime"}),
                Event::ConnectorDetailOpened,
            ),
            (
                json!({"event": "connector_connect_tapped", "app": "tui", "from": "extensions", "step": "setup"}),
                Event::ConnectorConnectTapped,
            ),
            (
                json!({"event": "connector_connect_finished", "app": "desktop", "from": "extensions", "outcome": "failed",
                    "error": "sign_in"}),
                Event::ConnectorConnectFinished,
            ),
            (json!({"event": "window_recovery", "app": "desktop", "outcome": "gave_up"}), Event::WindowRecovery),
            (json!({"event": "ssh_step_after_disconnect", "app": "desktop"}), Event::SshStepAfterDisconnect),
            (json!({"event": "chat_window_page_short", "app": "desktop"}), Event::ChatWindowPageShort),
            (
                json!({"event": "ssh_connect_problem", "app": "desktop", "problem": "unreachable"}),
                Event::SshConnectProblem,
            ),
            (
                json!({"event": "ssh_connect_problem", "app": "desktop", "problem": "host_missing"}),
                Event::SshConnectProblem,
            ),
            (json!({"event": "ssh_kex_gap", "app": "desktop", "reason": "unanswered"}), Event::SshKexGap),
            (
                json!({"event": "setup_terminal_failed", "app": "desktop", "reason": "outdated_host"}),
                Event::SetupTerminalFailed,
            ),
            (
                json!({"event": "computer_heading_tapped", "app": "desktop", "target": "reconnect"}),
                Event::ComputerHeadingTapped,
            ),
            (json!({"event": "continued_without_account", "app": "desktop"}), Event::ContinuedWithoutAccount),
            (json!({"event": "kofi_invite_shown", "app": "tui"}), Event::KofiInviteShown),
            (json!({"event": "kofi_invite_shown", "app": "tui", "ask": 2}), Event::KofiInviteShown),
            (json!({"event": "kofi_invite_answered", "app": "desktop", "opened": true}), Event::KofiInviteAnswered),
            (
                json!({"event": "kofi_invite_answered", "app": "desktop", "ask": 1, "opened": false}),
                Event::KofiInviteAnswered,
            ),
            (
                json!({"event": "memory_both_on_answered", "app": "tui", "confirmed": false}),
                Event::MemoryBothOnAnswered,
            ),
            (json!({"event": "whats_new_shown", "app": "tui"}), Event::WhatsNewShown),
            (json!({"event": "island_composition_reset", "app": "desktop"}), Event::IslandCompositionReset),
            (json!({"event": "message_copied", "app": "desktop", "part": "selection"}), Event::MessageCopied),
            (
                json!({"event": "network_setup", "app": "cli", "agent": "codex", "outcome": "added"}),
                Event::NetworkSetup,
            ),
            (
                json!({"event": "network_setup", "app": "cli", "agent": "opencode", "outcome": "failed",
                    "error": "unreadable_config"}),
                Event::NetworkSetup,
            ),
            (json!({"event": "panel_split", "app": "desktop", "on": true}), Event::PanelSplit),
            (json!({"event": "panel_maximized", "app": "desktop", "on": false}), Event::PanelMaximized),
            (json!({"event": "preview_opened", "app": "desktop", "from": "dev_server"}), Event::PreviewOpened),
            (
                json!({"event": "list_layout_changed", "app": "desktop", "list": "threads", "option": "computer", "on": true}),
                Event::ListLayoutChanged,
            ),
            (
                json!({"event": "threads_heading_mark", "app": "desktop", "source": "bot", "bot_status": false}),
                Event::ThreadsHeadingMark,
            ),
            (json!({"event": "markdown_marker_shown", "app": "desktop"}), Event::MarkdownMarkerShown),
            (json!({"event": "bot_drag_refused", "app": "desktop", "grouped": false}), Event::BotDragRefused),
            (
                json!({"event": "channel_version_refused", "app": "desktop", "needs": "host"}),
                Event::ChannelVersionRefused,
            ),
            (json!({"event": "window_fell_behind", "app": "desktop", "seconds": 12}), Event::WindowFellBehind),
            (
                json!({"event": "window_fell_behind", "app": "desktop", "seconds": 12, "catch_up": false}),
                Event::WindowFellBehind,
            ),
            (json!({"event": "hidden_section_toggled", "app": "desktop", "open": true}), Event::HiddenSectionToggled),
            (json!({"event": "bot_unhidden", "app": "tui", "source": "palette"}), Event::BotUnhidden),
            (json!({"event": "skill_chip_removed", "app": "tui", "place": "text"}), Event::SkillChipRemoved),
            (
                json!({"event": "plan_unavailable", "app": "desktop", "reason": "temp_folder", "at": "menu"}),
                Event::PlanUnavailable,
            ),
            (
                json!({"event": "command_bubble_unresolved", "app": "desktop", "where": "thread"}),
                Event::CommandBubbleUnresolved,
            ),
            (
                json!({"event": "notification_level_set", "app": "desktop", "level": "important"}),
                Event::NotificationLevelSet,
            ),
            (
                json!({"event": "desktop_notification_opened", "app": "desktop", "kind": "needs_input"}),
                Event::DesktopNotificationOpened,
            ),
            (
                json!({"event": "notifications_blocked", "app": "desktop", "hresult": "0x803E0114"}),
                Event::NotificationsBlocked,
            ),
            (json!({"event": "routine_runs_shown", "app": "tui", "on": false}), Event::RoutineRunsShown),
            (json!({"event": "fallback_reordered", "app": "desktop", "via": "keyboard"}), Event::FallbackReordered),
            (
                json!({"event": "join_offer_answered", "app": "desktop", "outcome": "kept_out"}),
                Event::JoinOfferAnswered,
            ),
            (
                json!({"event": "cloud_key_saved", "app": "desktop", "outcome": "refused", "provider": "instabox"}),
                Event::CloudKeySaved,
            ),
            (
                json!({"event": "cloud_computer_created", "app": "desktop", "outcome": "created", "provider": "boat"}),
                Event::CloudComputerCreated,
            ),
            (json!({"event": "cloud_offer_opened", "app": "desktop", "provider": "instabox"}), Event::CloudOfferOpened),
            (
                json!({"event": "cloud_computer_renamed", "app": "desktop", "outcome": "failed"}),
                Event::CloudComputerRenamed,
            ),
            (
                json!({"event": "cloud_computer_deleted", "app": "desktop", "outcome": "deleted", "provider": "boat"}),
                Event::CloudComputerDeleted,
            ),
            (
                json!({"event": "cloud_key_removed", "app": "desktop", "outcome": "removed", "provider": "instabox"}),
                Event::CloudKeyRemoved,
            ),
            (
                json!({"event": "cloud_snapshots_deleted", "app": "desktop", "outcome": "refused", "provider": "boat"}),
                Event::CloudSnapshotsDeleted,
            ),
            (
                json!({"event": "cloud_computer_imported", "app": "desktop", "outcome": "imported", "provider": "e2b"}),
                Event::CloudComputerImported,
            ),
            (json!({"event": "cloud_bots_moved", "app": "cli", "outcome": "export_failed"}), Event::CloudBotsMoved),
            (
                json!({"event": "reach_account_answered", "app": "desktop", "outcome": "own_relay"}),
                Event::ReachAccountAnswered,
            ),
            (
                json!({"event": "reach_account_answered", "app": "desktop", "outcome": "failed", "error": "refused"}),
                Event::ReachAccountAnswered,
            ),
        ];
        for (body, event) in cases {
            let mut expected = body.clone();
            let name = expected.as_object_mut().unwrap().remove("event").unwrap();
            assert_eq!(name, event.name(), "the catalog name");
            assert_eq!(read_json(&body), Some((event, expected)), "{body}");
        }
    }

    /// The desktop's plan panel reported these from 2.59.0 on, and the host refused both as unknown events.
    #[test]
    fn the_desktop_plan_events_get_through() {
        let cases = [
            (json!({"event": "plan_viewed", "app": "desktop", "version": 2}), "plan_viewed"),
            (json!({"event": "plan_tab_opened", "app": "desktop", "outcome": "shown"}), "plan_tab_opened"),
            (json!({"event": "plan_tab_opened", "app": "desktop", "outcome": "no_tab"}), "plan_tab_opened"),
        ];
        for (body, name) in cases {
            let (event, properties) = read_json(&body).unwrap_or_else(|| panic!("{body} is refused"));
            let mut expected = body.clone();
            expected.as_object_mut().unwrap().remove("event");
            assert_eq!((event.name(), properties), (name, expected));
        }
        let odd = read_json(&json!({"event": "plan_tab_opened", "outcome": "sideways"}));
        assert_eq!(odd.map(|(_, p)| p), Some(json!({"app": "desktop", "outcome": "other"})));
    }

    #[test]
    fn the_terminal_ui_body_reads_back() {
        let body = Track::body(App::Tui, Reported::ScreenViewed { screen: Screen::Memory });
        assert_eq!(body, json!({"event": "screen_viewed", "app": "tui", "screen": "memory"}));
        assert_eq!(
            Track::body(App::Tui, Reported::AppOpened { at_login: None }),
            json!({"event": "app_opened", "app": "tui"})
        );
    }
}
