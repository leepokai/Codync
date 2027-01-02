//! `track`: the app-level events the desktop app and terminal UI report. Only the catalog's
//! events and values get through (docs/reference/analytics-events.md): the host reads the body
//! into these types and builds the properties from them, so no client text can slip in.

use super::{Event, capture};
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
    /// ⌘V attached files to a desktop message box, with the phones' fields. `text` only on a paste with text too:
    /// whether it reached the field, never the text; `lost` is the dropped-text bug fixed in 2.65.0 (it stays at 0).
    ComposerFilesPasted {
        from: PasteSource,
        /// How many were attached.
        files: u32,
        outcome: PasteOutcome,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<PasteFailure>,
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<PastedText>,
    },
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
    DesktopAuthIssue {
        reason: DesktopAuthIssue,
    },
    SignedIn {
        #[serde(skip_serializing_if = "Option::is_none")]
        provider: Option<Provider>,
    },
    SignedOut,
    /// A secret the desktop app keeps at rest wasn't kept (once per run): it signs in again after a restart.
    SecretNotKept {
        kind: SecretKind,
        reason: NotKept,
    },
    ContinuedWithoutAccount,
    StarPromptAnswered {
        ask: Ask,
        starred: bool,
    },
    LinkOpened {
        link: Link,
    },
    /// No app opened a link the desktop app handed to the system.
    LinkOpenFailed {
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
    PanelTabsDragged {
        action: PanelDrag,
        outcome: PanelDragOutcome,
    },
    /// A member's line in a group about a task it started there was opened (desktop click).
    GroupTaskOpened {
        /// Whether the task was still in the member's work and its thread opened (else the member's chat did).
        found: bool,
    },
    /// The way into two bots' conversation was opened in the desktop app or the terminal.
    ConversationOpened {
        from: ConversationFrom,
        /// Whether the conversation was still there and opened; without it, what came of it opens in place.
        found: bool,
        /// Something was brought home from the round its capsule stands for.
        #[serde(default)]
        concluded: bool,
    },
    /// The line of answered requests in a chat was opened in the desktop app or the terminal.
    RequestsOpened {
        /// How many requests the line stands for.
        count: u32,
    },
    /// A line that stands for rows of conversations it opens in place was opened, in any app.
    ConversationUnfolded {
        what: Unfolded,
        count: u32,
    },
    /// A routine's line in the chat was opened (desktop click).
    RoutineNoticeOpened {
        /// How many runs the line stands for.
        count: u32,
    },
    /// A chat's `Created bot …` notice opened the new bot's chat (desktop click, terminal Return).
    CreatedBotOpened,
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
    /// `outcome` alone comes from desktop apps before 2.67.0.
    WindowRecovery {
        outcome: WindowRecoveryOutcome,
        /// Which of the app's windows crashed.
        #[serde(skip_serializing_if = "Option::is_none")]
        window: Option<CrashedWindow>,
        /// Whole minutes since its page loaded.
        #[serde(skip_serializing_if = "Option::is_none")]
        minutes_up: Option<u32>,
        /// Its page's memory as last read, at most a minute before.
        #[serde(skip_serializing_if = "Option::is_none")]
        memory_mb: Option<u32>,
        /// Nobody was at the computer: locked, or no input for 10 minutes.
        #[serde(skip_serializing_if = "Option::is_none")]
        away: Option<bool>,
    },
    /// The desktop chat window sat at its minimum with its page below the floor (#476, #1268); once per run.
    ChatWindowPageShort,
    SshStepAfterDisconnect,
    SshConnectProblem {
        problem: SshProblem,
    },
    /// The desktop app's own update failed: where, a category of what it ran into, and whether the person started it.
    AppUpdateFailed {
        stage: AppUpdateStage,
        error: AppUpdateError,
        manual: bool,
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
    /// A dictation a message box showed is over; `during` is the last phase it showed.
    DictationEnded {
        outcome: DictationOutcome,
        during: DictationPhase,
        engine: DictationEngine,
    },
    /// A press on the composer's Call button that began before Call was there, or just after it took `replaced`'s place, so
    /// it started no call.
    CallPressIgnored {
        replaced: CallReplaced,
    },
    /// Dictation's open microphone took long to deliver its first sound. `pill_shown`: the dictation bar already ran, so
    /// what was said meanwhile was lost.
    DictationSoundLate {
        delay_ms: u64,
        pill_shown: bool,
    },
    /// On-device speech ended, or couldn't start (macOS); without `engine` it didn't get as far as a language.
    OnDeviceSpeech {
        #[serde(rename = "use")]
        used_in: SpeechUse,
        #[serde(skip_serializing_if = "Option::is_none")]
        engine: Option<SpeechEngine>,
        /// The recognizer never gave the last words of something said in it; left out when it gave them all.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        last_words_missing: bool,
        outcome: SpeechOutcome,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<SpeechFailure>,
    },
    /// A language's speech model was downloaded, for the first dictation or call in it (macOS).
    SpeechModelDownload {
        engine: SpeechEngine,
        outcome: SpeechModelOutcome,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<SpeechFailure>,
        seconds: u64,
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
    /// A save would have overwritten an edit undone while that save was in flight.
    SettingsUndoPreserved,
    IslandCompositionReset,
    IslandOldReplyLeftOut,
    /// A message's right-click or hover Copy on the desktop copied the text selected in it or the whole message
    /// (`selection` is new in 2.57.3: before #758's fix, Copy ignored the selection).
    MessageCopied {
        part: CopiedPart,
    },
    /// A row of a desktop text field's right-click menu was picked: which, and whether it took; never the text.
    TextMenuUsed {
        action: TextMenuAction,
        outcome: TextMenuOutcome,
    },
    /// Another agent's or login's models were looked at in the desktop's model panel of a conversation, and one was picked
    /// or the panel closed without a change.
    AgentBrowsed {
        outcome: AgentBrowse,
    },
    /// A paste into a desktop terminal: whose terminal, and how it ended; never the text.
    TerminalPasted {
        terminal: PastedTerminal,
        outcome: TerminalPasteOutcome,
    },
    /// The desktop's spelling dictionary (Linux) couldn't be downloaded, or came on a later try. Before 2.65.0 there was
    /// no later try until the app was opened again.
    SpellingDictionaryDownload {
        outcome: SpellingDictionaryOutcome,
    },
    /// The message box over an artifact opened out of its button on the desktop, or folded back into it.
    ArtifactBoxToggled {
        open: bool,
        by: ArtifactBoxToggle,
        /// It held an unsent message then, never which.
        draft: bool,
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
    /// In a low desktop window More took the place of four of the rail's pages (once per app session and outcome). `fits`:
    /// the rest has room with it. Without, the rail is cut off, as the account's avatar was before 2.67.1 while an update
    /// or the account notice showed.
    RailMoreShown {
        fits: bool,
    },
    /// A page was opened from the rail's More: which.
    RailMoreUsed {
        page: MorePage,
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
    /// A desktop settled approval line's content ran past the line (once per app session): an outcome (a long path)
    /// that didn't give way with an ellipsis, fixed in 2.65.0; it stays at 0. Never the request or outcome text.
    ApprovalOutcomeOverflow {
        row: ApprovalRow,
    },
    /// A text of the desktop's window ran past the button or title it stands on, as the pointer came to it (once per
    /// app session and part), fixed in 2.65.0; it stays at 0. Never the text.
    TextOverflow {
        part: TextPart,
    },
    /// A bot dragged on the desktop's Bots list was dropped on another computer's row, which it can't join.
    /// `grouped: false` is the merged-list bug fixed in 2.56.2 (Group by computer off kept computers apart): it stays at 0.
    BotDragRefused {
        grouped: bool,
    },
    /// What came of choosing a new group chat's computer, where there were several.
    GroupPlaced {
        outcome: Placement,
        /// The user picked the computer, not the form (`made`, `failed`).
        #[serde(skip_serializing_if = "Option::is_none")]
        chosen: Option<bool>,
        /// What stood in the way (`blocked`), once per reason and form.
        #[serde(skip_serializing_if = "Option::is_none")]
        why: Option<GroupBarrier>,
        /// How many computers there were to choose from.
        computers: u32,
    },
    /// A computer refused the desktop's encrypted channel (its Codync Cloud computer) for a version.
    ChannelVersionRefused {
        needs: VersionNeeds,
    },
    /// The desktop's Codync Cloud computer stayed behind its `minHost` for the whole wait for its update (#802).
    CloudUpdateStalled,
    /// The desktop's channel to a Codync Cloud computer gave up on its relay socket (#1459).
    RelaySocketDropped {
        cause: RelaySocketDrop,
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
    /// Settings → General → System → Show in menu bar was switched on a Mac: off hides the desktop app's icon there.
    MenuBarIconShown {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelDrag {
    Reorder,
    Pan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelDragOutcome {
    Changed,
    Unchanged,
    Cancelled,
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

/// The desktop app's window whose page crashed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrashedWindow {
    Chat,
    Island,
    Pairing,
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

/// Where the desktop app's own update failed (`app_update_failed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppUpdateStage {
    Check,
    Download,
    /// macOS's installer refused the download.
    Unpack,
    /// Stopping the host before the installer runs.
    Prepare,
    Install,
    /// The app closed for the release and opened again without it.
    Swap,
    #[serde(other)]
    Other,
}

/// What the desktop app's update ran into, as a category (`apps/desktop/src/shared/update-failure.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppUpdateError {
    Network,
    /// The app runs from a disk image or a translocated copy, which Squirrel.Mac can't replace.
    ReadOnly,
    Permission,
    DiskFull,
    Signature,
    /// The release feed or its files (electron-updater's `ERR_UPDATER_*`).
    Feed,
    /// macOS's installer found the old app still running.
    AppRunning,
    /// macOS's installer never got to it.
    NotRun,
    /// macOS's installer began and never ended: a shutdown or a logout killed it.
    Interrupted,
    #[serde(other)]
    Other,
}

/// Why an SSH computer isn't connected: it doesn't answer, a computer that had the host no longer runs it, or it never had it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SshProblem {
    Unreachable,
    TunnelSilent,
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

/// A secret the desktop app keeps at rest (`sealed-file`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretKind {
    Session,
    DeviceKey,
    #[serde(other)]
    Other,
}

/// The desktop app couldn't restore a session or wasn't the default for its browser callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopAuthIssue {
    CallbackNotDefault,
    RestoreRejected,
    RestoreInactive,
    RestoreNetwork,
    RestoreService,
    RestoreOther,
    #[serde(other)]
    Other,
}

/// Why a secret wasn't kept: no OS encryption on this computer, or its saved copy couldn't be unsealed (deleted).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotKept {
    NoEncryption,
    Unreadable,
    ReadFailed,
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
    /// A web address written out bare in a chat reply.
    BareUrl,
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
    BotDetails,
    BotComputer,
    /// The details panel's Browser tab (desktop).
    BotBrowser,
    /// The live view of a bot's own browser.
    OwnBrowser,
    BrowserSessions,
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
    /// A reply's link, from its menu.
    Link,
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

/// How a spelling dictionary's download went (`Reported::SpellingDictionaryDownload`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpellingDictionaryOutcome {
    Failed,
    Recovered,
    #[serde(other)]
    Other,
}

/// A page the desktop's rail keeps under More in a low window (`Reported::RailMoreUsed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MorePage {
    Workflows,
    Browser,
    Network,
    /// Extensions.
    Marketplace,
    #[serde(other)]
    Other,
}

/// A row of a text field's right-click menu (`Reported::TextMenuUsed`): a spelling suggestion, Add to dictionary, or an
/// editing command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextMenuAction {
    Suggestion,
    Learn,
    Cut,
    Copy,
    Paste,
    SelectAll,
    #[serde(other)]
    Other,
}

/// Whether a picked row took: `failed` when the field was gone, or the system's dictionary refused the word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextMenuOutcome {
    Done,
    Failed,
    #[serde(other)]
    Other,
}

/// How looking at another agent's models ended (`Reported::AgentBrowsed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentBrowse {
    Picked,
    Left,
    #[serde(other)]
    Other,
}

/// The terminal a paste went into (`Reported::TerminalPasted`): an agent's install or sign-in, or the user's own shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PastedTerminal {
    Setup,
    Shell,
    #[serde(other)]
    Other,
}

/// How a paste into a terminal ended: typed into it, nothing on the clipboard, not taken by the computer, or its key
/// pressed and no paste came.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalPasteOutcome {
    Done,
    Empty,
    Failed,
    Ignored,
    #[serde(other)]
    Other,
}

/// What opened the message box over an artifact (`Reported::ArtifactBoxToggled`: its button, a draft left in it, the voice
/// input shortcut) or folded it away (the box's own button, Escape, a message sent).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactBoxToggle {
    Button,
    Draft,
    VoiceKey,
    Escape,
    Sent,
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

/// Where a paste into a desktop message box came from (`composer_files_pasted`): its field (the phones' + menu has
/// no desktop counterpart).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PasteSource {
    Field,
    #[serde(other)]
    Other,
}

/// How a file paste ended (`composer_files_pasted`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PasteOutcome {
    Attached,
    /// None was added (`error` says why).
    Failed,
    #[serde(other)]
    Other,
}

/// Why a file paste added nothing (`composer_files_pasted`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PasteFailure {
    /// None of its files could be read.
    Unreadable,
    /// Every one was over 100 MB.
    TooLarge,
    #[serde(other)]
    Other,
}

/// Whether a paste's text reached the field beside its files (`composer_files_pasted`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PastedText {
    Kept,
    Lost,
    #[serde(other)]
    Other,
}

/// What a text ran out of (`text_overflow`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextPart {
    /// A title between the buttons of a bar.
    Title,
    Button,
    ErrorCard,
    #[serde(other)]
    Other,
}

/// What came of a new group chat's computer (`group_placed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    Made,
    Failed,
    Blocked,
    #[serde(other)]
    Other,
}

/// What keeps bots from sharing a new group, or it from being made (`group_placed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupBarrier {
    Update,
    Apart,
    Account,
    Kept,
    Offline,
    #[serde(other)]
    Other,
}

/// Which settled approval line ran over (`approval_outcome_overflow`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalRow {
    /// One settled request's own line.
    Single,
    /// The folded line of several requests in a row that ended alike.
    Grouped,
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

/// The button Call took the place of, in a message box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallReplaced {
    Interrupt,
    Stop,
    Send,
    #[serde(other)]
    Other,
}

/// How a dictation into a message box ended. `Discarded`: its X. `Interrupted`: another chat, a call, the box went away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DictationOutcome {
    Stopped,
    Sent,
    Discarded,
    Interrupted,
    Failed,
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DictationPhase {
    Downloading,
    Listening,
    Transcribing,
    #[serde(other)]
    Other,
}

/// Who wrote a dictation down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DictationEngine {
    OnDevice,
    Openai,
    Gemini,
    #[serde(other)]
    Other,
}

/// What on-device speech was for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeechUse {
    Dictation,
    Call,
    #[serde(other)]
    Other,
}

/// Which of Apple's recognizers hears the words (`apps/speech-apple`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeechEngine {
    SpeechTranscriber,
    DictationTranscriber,
    /// Before macOS 26.
    SpeechRecognizer,
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeechOutcome {
    Done,
    Failed,
    #[serde(other)]
    Other,
}

/// How a speech model's download ended; `Cancelled`: nobody waited for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeechModelOutcome {
    Installed,
    Cancelled,
    Failed,
    #[serde(other)]
    Other,
}

/// Why on-device speech couldn't start, or gave up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeechFailure {
    MicrophoneAccess,
    Microphone,
    Language,
    Offline,
    Download,
    Recognition,
    /// Before macOS 26: Speech Recognition isn't allowed.
    SpeechAccess,
    /// Before macOS 26: Siri and Dictation are both off.
    DictationOff,
    /// This build has no speech helper, or it can't run.
    Unavailable,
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
    Boxd,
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

/// What a folded line of conversations opened to (`conversation_unfolded`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unfolded {
    /// Talks that are over and brought nothing, in a chat or thread.
    Talks,
    /// The earlier rounds' records a round began with, on its page.
    Records,
    /// What led to an answer, in a group or on a page.
    Steps,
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

/// Why the desktop gave up on a relay socket: `silent`, nothing heard past its heartbeat's limit; `wake`, dropped when
/// the computer woke from sleep, in case it was half-open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelaySocketDrop {
    Silent,
    Wake,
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
    capture(hub, event, properties);
    Ok(())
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
        let paste = json!({"event": "composer_files_pasted", "from": "field", "files": 1, "outcome": "attached",
            "text": "what is in this picture", "name": "shot.png"});
        let (_, p) = read_json(&paste).unwrap();
        assert_eq!(p, json!({"app": "desktop", "from": "field", "files": 1, "outcome": "attached", "text": "other"}));
        let overflow =
            json!({"event": "approval_outcome_overflow", "row": "single", "outcome": "Yes, trust ~/src/app"});
        let (_, p) = read_json(&overflow).unwrap();
        assert_eq!(p, json!({"app": "desktop", "row": "single"}));
    }

    #[test]
    fn desktop_auth_reports_only_known_reasons_and_drops_private_fields() {
        for reason in [
            "callback_not_default",
            "restore_rejected",
            "restore_inactive",
            "restore_network",
            "restore_service",
            "restore_other",
            "untrusted text",
        ] {
            let body = json!({"event": "desktop_auth_issue", "reason": reason, "url": "private", "token": "private"});
            let (event, properties) = read_json(&body).unwrap();
            assert_eq!(event.name(), "desktop_auth_issue");
            let expected = if reason == "untrusted text" { "other" } else { reason };
            assert_eq!(properties, json!({"app": "desktop", "reason": expected}));
        }
        let file = json!({"event": "secret_not_kept", "kind": "session", "reason": "read_failed"});
        let (_, properties) = read_json(&file).unwrap();
        assert_eq!(properties, json!({"app": "desktop", "kind": "session", "reason": "read_failed"}));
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
                json!({"event": "composer_files_pasted", "app": "desktop", "from": "field", "files": 1,
                    "outcome": "attached", "text": "lost"}),
                Event::ComposerFilesPasted,
            ),
            (
                json!({"event": "composer_files_pasted", "app": "desktop", "from": "field", "files": 0,
                    "outcome": "failed", "error": "too_large"}),
                Event::ComposerFilesPasted,
            ),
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
                json!({"event": "secret_not_kept", "app": "desktop", "kind": "device_key", "reason": "no_encryption"}),
                Event::SecretNotKept,
            ),
            (
                json!({"event": "star_prompt_answered", "app": "desktop", "ask": "second", "starred": true}),
                Event::StarPromptAnswered,
            ),
            (json!({"event": "link_opened", "app": "desktop", "link": "install_command"}), Event::LinkOpened),
            (json!({"event": "link_opened", "app": "desktop", "link": "markdown"}), Event::LinkOpened),
            (json!({"event": "link_opened", "app": "desktop", "link": "bare_url"}), Event::LinkOpened),
            (json!({"event": "preview_opened", "app": "desktop", "from": "link"}), Event::PreviewOpened),
            (json!({"event": "dev_server_action", "app": "desktop", "action": "open"}), Event::DevServerAction),
            (json!({"event": "voice_note_played", "app": "desktop", "outcome": "played"}), Event::VoiceNotePlayed),
            (
                json!({"event": "voice_note_played", "app": "desktop", "outcome": "failed", "error": "load"}),
                Event::VoiceNotePlayed,
            ),
            (
                json!({"event": "dictation_ended", "app": "desktop", "outcome": "discarded", "during": "transcribing", "engine": "openai"}),
                Event::DictationEnded,
            ),
            (
                json!({"event": "dictation_ended", "app": "desktop", "outcome": "sent", "during": "listening", "engine": "on_device"}),
                Event::DictationEnded,
            ),
            (json!({"event": "call_press_ignored", "app": "desktop", "replaced": "stop"}), Event::CallPressIgnored),
            (
                json!({"event": "dictation_sound_late", "app": "desktop", "delay_ms": 900, "pill_shown": false}),
                Event::DictationSoundLate,
            ),
            (
                json!({"event": "on_device_speech", "app": "desktop", "use": "call", "engine": "speech_transcriber", "outcome": "done"}),
                Event::OnDeviceSpeech,
            ),
            (
                json!({"event": "on_device_speech", "app": "desktop", "use": "call", "engine": "speech_recognizer", "last_words_missing": true, "outcome": "done"}),
                Event::OnDeviceSpeech,
            ),
            (
                json!({"event": "on_device_speech", "app": "desktop", "use": "dictation", "outcome": "failed", "error": "microphone_access"}),
                Event::OnDeviceSpeech,
            ),
            (
                json!({"event": "speech_model_download", "app": "desktop", "engine": "dictation_transcriber", "outcome": "installed", "seconds": 9}),
                Event::SpeechModelDownload,
            ),
            (
                json!({"event": "speech_model_download", "app": "desktop", "engine": "speech_transcriber", "outcome": "failed", "error": "download", "seconds": 30}),
                Event::SpeechModelDownload,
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
            (
                json!({"event": "panel_tabs_dragged", "app": "desktop", "action": "pan", "outcome": "changed"}),
                Event::PanelTabsDragged,
            ),
            (json!({"event": "group_task_opened", "app": "desktop", "found": true}), Event::GroupTaskOpened),
            (
                json!({"event": "conversation_opened", "app": "desktop", "from": "row", "found": false, "concluded": true}),
                Event::ConversationOpened,
            ),
            (json!({"event": "requests_opened", "app": "desktop", "count": 4}), Event::RequestsOpened),
            (
                json!({"event": "conversation_unfolded", "app": "desktop", "what": "talks", "count": 3}),
                Event::ConversationUnfolded,
            ),
            (json!({"event": "routine_notice_opened", "app": "desktop", "count": 13}), Event::RoutineNoticeOpened),
            (json!({"event": "created_bot_opened", "app": "desktop"}), Event::CreatedBotOpened),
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
            (
                json!({"event": "window_recovery", "app": "desktop", "outcome": "reloaded", "window": "island",
                    "minutes_up": 75, "memory_mb": 3900, "away": true}),
                Event::WindowRecovery,
            ),
            (json!({"event": "ssh_step_after_disconnect", "app": "desktop"}), Event::SshStepAfterDisconnect),
            (json!({"event": "chat_window_page_short", "app": "desktop"}), Event::ChatWindowPageShort),
            (
                json!({"event": "ssh_connect_problem", "app": "desktop", "problem": "unreachable"}),
                Event::SshConnectProblem,
            ),
            (
                json!({"event": "ssh_connect_problem", "app": "desktop", "problem": "tunnel_silent"}),
                Event::SshConnectProblem,
            ),
            (
                json!({"event": "ssh_connect_problem", "app": "desktop", "problem": "host_missing"}),
                Event::SshConnectProblem,
            ),
            (json!({"event": "ssh_kex_gap", "app": "desktop", "reason": "unanswered"}), Event::SshKexGap),
            (
                json!({"event": "app_update_failed", "app": "desktop", "stage": "unpack", "error": "read_only", "manual": false}),
                Event::AppUpdateFailed,
            ),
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
            (json!({"event": "settings_undo_preserved", "app": "desktop"}), Event::SettingsUndoPreserved),
            (json!({"event": "island_composition_reset", "app": "desktop"}), Event::IslandCompositionReset),
            (json!({"event": "island_old_reply_left_out", "app": "desktop"}), Event::IslandOldReplyLeftOut),
            (json!({"event": "message_copied", "app": "desktop", "part": "selection"}), Event::MessageCopied),
            (
                json!({"event": "text_menu_used", "app": "desktop", "action": "suggestion", "outcome": "done"}),
                Event::TextMenuUsed,
            ),
            (
                json!({"event": "text_menu_used", "app": "desktop", "action": "select_all", "outcome": "failed"}),
                Event::TextMenuUsed,
            ),
            (json!({"event": "agent_browsed", "app": "desktop", "outcome": "left"}), Event::AgentBrowsed),
            (
                json!({"event": "terminal_pasted", "app": "desktop", "terminal": "setup", "outcome": "ignored"}),
                Event::TerminalPasted,
            ),
            (
                json!({"event": "spelling_dictionary_download", "app": "desktop", "outcome": "recovered"}),
                Event::SpellingDictionaryDownload,
            ),
            (
                json!({"event": "artifact_box_toggled", "app": "desktop", "open": true, "by": "voice_key", "draft": false}),
                Event::ArtifactBoxToggled,
            ),
            (
                json!({"event": "artifact_box_toggled", "app": "desktop", "open": false, "by": "escape", "draft": true}),
                Event::ArtifactBoxToggled,
            ),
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
            (json!({"event": "rail_more_shown", "app": "desktop", "fits": true}), Event::RailMoreShown),
            (json!({"event": "rail_more_used", "app": "desktop", "page": "marketplace"}), Event::RailMoreUsed),
            (json!({"event": "markdown_marker_shown", "app": "desktop"}), Event::MarkdownMarkerShown),
            (
                json!({"event": "approval_outcome_overflow", "app": "desktop", "row": "grouped"}),
                Event::ApprovalOutcomeOverflow,
            ),
            (json!({"event": "text_overflow", "app": "desktop", "part": "title"}), Event::TextOverflow),
            (json!({"event": "bot_drag_refused", "app": "desktop", "grouped": false}), Event::BotDragRefused),
            (
                json!({"event": "group_placed", "app": "desktop", "outcome": "made", "chosen": true, "computers": 2}),
                Event::GroupPlaced,
            ),
            (
                json!({"event": "group_placed", "app": "desktop", "outcome": "blocked", "why": "account", "computers": 3}),
                Event::GroupPlaced,
            ),
            (
                json!({"event": "channel_version_refused", "app": "desktop", "needs": "host"}),
                Event::ChannelVersionRefused,
            ),
            (json!({"event": "cloud_update_stalled", "app": "desktop"}), Event::CloudUpdateStalled),
            (json!({"event": "relay_socket_dropped", "app": "desktop", "cause": "silent"}), Event::RelaySocketDropped),
            (json!({"event": "relay_socket_dropped", "app": "desktop", "cause": "wake"}), Event::RelaySocketDropped),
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
            (json!({"event": "menu_bar_icon_shown", "app": "desktop", "on": false}), Event::MenuBarIconShown),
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
            (
                json!({"event": "cloud_computer_created", "app": "desktop", "outcome": "created", "provider": "boxd"}),
                Event::CloudComputerCreated,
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

    /// All that `apps/desktop/src/shared/update-failure.ts` sends: one the host doesn't know is counted as `other`.
    #[test]
    fn a_failed_app_update_keeps_every_stage_and_reason() {
        for stage in ["check", "download", "unpack", "prepare", "install", "swap"] {
            for error in [
                "network",
                "read_only",
                "permission",
                "disk_full",
                "signature",
                "feed",
                "app_running",
                "not_run",
                "interrupted",
                "other",
            ] {
                let body = json!({"event": "app_update_failed", "stage": stage, "error": error, "manual": true});
                let (event, properties) = read_json(&body).unwrap();
                assert_eq!(event.name(), "app_update_failed");
                assert_eq!(properties, json!({"app": "desktop", "stage": stage, "error": error, "manual": true}));
            }
        }
    }

    #[test]
    fn a_link_no_app_opened_is_reported_with_its_kind() {
        let body = json!({"event": "link_open_failed", "app": "desktop", "link": "bare_url"});
        let (event, properties) = read_json(&body).expect("a known event");
        assert_eq!(event.name(), "link_open_failed");
        assert_eq!(properties, json!({"app": "desktop", "link": "bare_url"}));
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
