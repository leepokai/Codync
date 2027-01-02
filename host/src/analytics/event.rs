//! The events the host reports, and the name each one is sent under.

use serde::Deserialize;

/// Everything the host reports. Names follow the `object_verb` convention; each event's
/// sender and properties: docs/reference/analytics-events.md.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    AppOpened,
    WindowOpened,
    /// A `PageUp` in the desktop message box found the conversation's view keyboard-scrollable: the
    /// composer-scroll bug has returned (the fix clips the hidden measuring copy).
    ComposerPageupScrolledChat,
    /// A desktop or terminal UI draft came back without some of its files (`reported::Reported`).
    DraftFilesRestoreFailed,
    /// ⌘V attached files to a desktop message box (`reported::Reported`).
    ComposerFilesPasted,
    HostStarted,
    /// The desktop app's full Quit: carried out (stopping the host), canceled at its prompt, or its host wouldn't stop.
    AppQuit,
    /// The desktop app couldn't make the host's start at login follow its Open at login (`codync-host login`).
    HostLoginStartFailed,
    /// The watchdog aborted the last host process, which had stopped answering, and the service started this one.
    HostRestartedStuck,
    /// The relay stopped answering, or taking data, on a connection that looked open (`after`, `relay`).
    RelayConnectionDead,
    /// The relay closed a device's link for sending more than it allows in 10 s (`relay`).
    RelayLinkRateLimited,
    /// A webhook snapshot could not be read. Count the first deferral until sync succeeds.
    RelayHookSyncDeferred,
    /// `host.log` passed its 10 MB while the host ran and moved to `host.log.1` (`logging::rotate_loop`).
    HostLogRotated,
    /// The host answered its own probe over 5 s late, once per run: it can't keep up with its bots
    /// (`watchdog::fell_behind`).
    HostFellBehind,
    /// An older host's database was brought up to date at start (`from`, `seconds`, `megabytes`).
    DatabaseUpgraded,
    /// A program on this computer called the API with a token this host doesn't hold, or with this host's while
    /// another user runs it, such as a terminal UI on another user's port (`reason`); each once per host run.
    LocalTokenRejected,
    /// The login shell's PATH couldn't be read (`stage`: `startup` or `refresh`), so agents miss the tools a fresh
    /// terminal finds; the host's start PATH no longer shadows them once read (`backends::hydrate_path`).
    LoginPathUnreadable,
    /// A turn left running in its agent's shim across a host restart: `left` as the host stopped, then `adopted` or
    /// `failed` (resumed instead) by the next host (`agent::bot::adopt`).
    TurnKept,
    /// Agents that had outlived their shim, or their adapter and shim both, were stopped before another took their
    /// session (`count`; `outcome`: `stopped`, `failed`) (`agent::shim`).
    OrphanAgentsStopped,
    /// A piece of handoff state the last host saved didn't read (`kind`, `version`, `reason`), so this host went on
    /// without it (`store::durable`).
    HandoffRestoreFailed,
    /// A live bot (not a thread) had no actor when a change reached it, so it got one then (`Hub::reconfigure`).
    BotActorMissing,
    /// A bot's actor broke and another took its place (`turn`: what became of the turn it broke in,
    /// `analytics::BrokenTurn`).
    BotActorDied,
    /// A bot waited over 5 s for one step around its agent's work, taking no message meanwhile (`by`, `seconds`)
    /// (`agent::bot::held_up`).
    BotHeldUp,
    /// A client's bot form save put a bot's agent back on the one it left less than ten seconds before (`agent`: the
    /// one it is on again): the client saved an old copy of the bot over the change (`hub::agent_flip`).
    BotAgentReverted,
    OnboardingCompleted,
    ComputerAccessFinished,
    /// Computer access setup picked up on the page it was on when the app quit (macOS's Quit & Reopen for a permission).
    ComputerAccessResumed,
    SignInStarted,
    SignInFailed,
    DesktopAuthIssue,
    SignedIn,
    SignedOut,
    /// The desktop app couldn't keep a secret at rest sealed (`reported::Reported`), so it signs in again after a restart.
    SecretNotKept,
    PairingCodeCreated,
    DevicePaired,
    AccessRequestDenied,
    DeviceRevoked,
    PhoneConnected,
    StarPromptAnswered,
    LinkOpened,
    LinkOpenFailed,
    ScreenViewed,
    RemoteScreenPaused,
    ImagePreviewOpened,
    ImagePreviewAction,
    /// A connector's detail sheet opened (from Extensions or a chat's connection request); nothing connects yet.
    ConnectorDetailOpened,
    /// Connect tapped on a connector's detail sheet.
    ConnectorConnectTapped,
    /// What a Connect on a connector's detail sheet came to.
    ConnectorConnectFinished,
    ConversationFindOpened,
    ConversationFindSearched,
    QuoteOpened,
    /// A row of a bot's threads outside its seats was opened (a thread that takes no seat, or a group chat).
    OutsideThreadOpened,
    /// A member's line in a group about a task it started there was opened.
    GroupTaskOpened,
    PanelTabsDragged,
    /// A bot's way into a conversation with another bot was clicked.
    ConversationOpened,
    /// The line answered requests fold to was opened, standing for one or several in a row.
    RequestsOpened,
    /// Folded talks, or the records a round began with, were opened in place.
    ConversationUnfolded,
    /// A routine's line in the chat was opened, standing for one run or several in a row.
    RoutineNoticeOpened,
    /// A chat's `Created bot …` notice opened the new bot's chat.
    CreatedBotOpened,
    /// A chat's `Planning · …` notice opened its plan thread (in the panel beside the chat, or on Threads).
    PlanNoticeOpened,
    /// A row of a task that needs the user was opened: its thread, or the chat at its card (found or not).
    NeedsYouOpened,
    BotCreated,
    BotUpdated,
    BotsReordered,
    /// The user made a bot the lead, or took the role from one (`setLead`, `removeLead`).
    LeadChanged,
    SectionRenamed,
    ComputerRenamed,
    BotDeleted,
    MessageSent,
    /// A bot's message held web citations in its agent's own form (`codync_agent::native::codex::citations`).
    MessageCitations,
    /// The user had a queued message handled now (`agent::bot::steer`).
    MessageSteered,
    StopCrossedMessage,
    /// The user sent one of the agent's own `/` commands (`agent::bot::commands`).
    AgentCommandSent,
    /// A message opens with a skill the bot's agent has on disk but didn't list, so it went as plain text.
    AgentSkillUnlisted,
    /// As the host started, saved agent command lists had skills marked wrong (saved by an older host, or a skill's
    /// file came or went since), so they were marked again (`agent::bot::commands::remark_saved`).
    AgentSkillsRemarked,
    /// As the host started, what the plugins' `<plugin>:<name>` commands in saved lists are: skills (chips),
    /// commands, or unknown, a plugin layout Codync doesn't read (`codync_agent::skill_files::plugin_entry`).
    PluginSkillsChecked,
    /// An agent's own skills folder holds skills Codync doesn't read, so its list misses them (`agent::gear`).
    AgentSkillsUnread,
    /// A host without a saved ACP registry couldn't download it: `outcome` `failed` at the first try, `recovered` when
    /// a later one got it (`codync_agent::registry::FirstDownload`). Before 2.64.3 the next try was a day later.
    AgentRegistryMissing,
    /// A registry build was installed into its build folder, or failed to (`codync_agent::registry::Installed`): `agent`,
    /// `kind` (`download` | `npm`), `outcome`, the failure's `error` category, `seconds`.
    AgentBuildInstalled,
    /// An agent runs with none of Codync's tools, and the chat said so (`codync_agent::pi::ToolsMissing`).
    AgentToolsMissing,
    /// The user's message asked for skills by `/<id>` (`market::asked_skills`).
    SkillCommandSent,
    /// A client's message box took a picked skill out whole: its chip, or Backspace at a skill word's end.
    SkillChipRemoved,
    /// A sent message that starts with a `/command` found no bot to read its commands from, so its bubble drew them
    /// as plain text (`where`: `chat` | `thread`; a thread's entry carries the thread's id, not its bot's).
    CommandBubbleUnresolved,
    /// A plan thread opened (`chat::work::plan`): `via`, `agent`, `hold` (always `sandbox`), `snapshot`.
    PlanOpened,
    /// A plan thread wasn't opened (`reason`).
    PlanOpenRefused,
    /// A plan thread saved a version of its plan (`version`, `size`).
    PlanSaved,
    /// Plan mode wasn't available: the sandbox can't hold the agent in its folder here (`reason`, `agent`, `at`).
    PlanUnavailable,
    /// A plan thread's agent proposed starting work (`version`, `parts`).
    PlanWorkProposed,
    /// A start card ended (`outcome`).
    PlanWorkAnswered,
    /// Work started from a plan (`via`, `threads`, `version`).
    PlanWorkStarted,
    /// A `/side` question ran off to the side (`chat::side`).
    SideAsked,
    /// A `/side` question ended: the side agent answered, a card it asked about expired, or it failed.
    SideAnswered,
    /// A `/side` question wasn't run: the OS sandbox doesn't hold its agent here (`reason`).
    SideUnavailable,
    /// A side question's approval card was shown or ended (`card`).
    SideCard,
    /// An agent started in the OS sandbox (`sandbox`): its kind (`plan`, `side`), backend and support.
    SandboxStarted,
    CacheWarmingApplied,
    /// An agent's sandbox couldn't be set up, so its turn didn't start: the kind and the failure's category.
    SandboxStartFailed,
    /// Locked paths a sandboxed agent changed were put back after its turn (Linux): how many.
    SandboxLockRestored,
    /// An outside app's thread at Auto took a turn at Ask: the OS sandbox can't hold its agent here.
    AppThreadAskWithoutSandbox,
    /// The user changed a bot's Sandbox setting (`sandbox::set`): what it is now, never a folder's path.
    SandboxSettingChanged,
    /// What holds a bot's agent changed since its last turn: its setting, or the agent's own sandbox turned on or off.
    SandboxHeldChanged,
    /// A sandboxed agent's connection was refused (`sandbox::Proxy`): why, never where to. Once per domain and agent.
    SandboxNetworkBlocked,
    /// A card about a domain a sandboxed agent wanted to reach was answered, or expired: how, never the domain.
    SandboxNetworkAnswered,
    /// A dreaming run failed (`chat::memory::dream`): its category and how many runs in a row have (#772).
    DreamFailed,
    /// A dreaming run ended (`chat::memory::dream`): its outcome, what it wrote, how long it took.
    DreamRan,
    /// A bot called one of its memory tools (`chat::memory::tools`): which, how, and why it was refused.
    MemoryTool,
    /// The user changed memory on an app's memory screen (`chat::memory::edit_api`): what, and how it went.
    MemoryEdited,
    /// The user brought Claude Code's own memory into a bot's (`chat::memory::claude_import`): how many, and why
    /// the rest weren't.
    MemoryImported,
    /// A bot's new Codex session was put in Codex's own Codync section, or wasn't (`agent::bot::codex_section`).
    CodexSessionFiled,
    /// A bot's Codex session opened, in the mode Codex's own config gave it (`agent::bot::modes`): a Codync-picked
    /// preset there would be the bug where every Codex session opened in Auto review.
    CodexSessionOpened,
    QueuedMessageRemoved,
    /// Edit on a queued message (`recallQueued`): back to the message box, or too late.
    QueuedMessageRecalled,
    TurnStopped,
    /// A stopped turn's agent didn't wind down within `CANCEL_GRACE`, so the host stopped its process (`agent::bot`).
    StopForced,
    /// Before it heard a turn's prompt, the agent asked the user something or didn't answer (`agent::bot::opening`):
    /// such a turn couldn't be answered or stopped until 2.67.1.
    SessionStartStalled,
    TurnFinished,
    /// A reply said something and then passed too ("Done. (pass)"), so the token was cut from it (`agent::bot::turn`);
    /// it was shown until 2.65.0.
    PartingPassCut,
    /// A turn moved on to the bot's next agent (`agent::fallback`).
    AgentFellBack,
    /// A turn failed where the chain couldn't move on for Codync's own lack (`cause`): nothing of the turn to send
    /// again, or a turn of the agent's own that didn't say why it failed.
    FallbackMissed,
    /// Clearing the bot’s parked conversations failed during a reset.
    ParkedSessionResetFailed,
    /// The line of a move to the bot's next agent couldn't say why it left the one before (`tell_switch`).
    FallbackReasonMissing,
    /// A thread found at host start on fallbacks its bot no longer has (`chat::work::align_threads`, which fixes it).
    ThreadFallbacksStale,
    /// The user picked an agent, login or model in a bot chat's message box (`setChatModel`, `chat::chat_model`):
    /// `agent`, and `onFallback` when the bot ran on a fallback then.
    ChatModelPicked,
    /// A conversation went back to the agent heading its chain (`trigger`: `auto` at a turn's start, `manual` for
    /// Switch back or a pick), from a fallback.
    AgentReturned,
    /// An agent failed again within ten minutes of being gone back to, so its rest doubled (`rest::record`).
    FallbackFlapped,
    /// A check showed that the usage limit a login rested for was reset before its time, so its rest ended
    /// (`rest::Check`): `agent`, and how many waiting turns went out (`resent`).
    LimitResetEarly,
    /// A model's own limit moved a turn to the next model on the same login (`from`, `to`: model families).
    ModelFellBack,
    /// Every agent of a chain rested, so the turn's messages wait to go out again when the first one recovers
    /// (`scheduled`), went out (`sent`), or the user cancelled it (`cancelled`): `outcome`.
    Resend,
    /// A turn failed while the computer was offline, so the chain didn't move on and it waits for the network
    /// (`outcome`: `waiting`, with the `reason` the agent's error would have moved on for; `resent` once back online, with
    /// `restsEnded`; `cancelled`): `agent::fallback::network`.
    NetworkWait,
    /// The user moved a bot with a conversation to another login: its next message carries a recap
    /// (`agent::bot::fallback::handoff`).
    AgentSwitchedByUser,
    /// An agent taking over a bot's chat was told what came before (`agent::fallback::carry`).
    HandoffCarried,
    /// Recorded work recovered for a resumed request.
    HandoffRecovery,
    /// A bot's agent stopped to give back what it held (`agent::bot::lifecycle`).
    AgentRetired,
    /// A bot's idle agent stayed because something it started runs detached (`agent::bot::lifecycle`), once per
    /// process; Claude Code's git watcher counted as that until 2.63.0.
    AgentIdleHeld,
    /// A bot's session started without one of its projects: its agent takes no other folders, or the project is
    /// gone (`agent::bot::session`, #803): `agent`, `reason`.
    ProjectFolderWithheld,
    /// The registry OpenCode standing in for an installed 1.x was told to import `auth.json`'s logins again, or
    /// couldn't be (`agent::bot::opencode_logins`, fixed in 2.57.3): `outcome`.
    OpencodeLoginsImported,
    /// A bot's `type_login` typed a saved login, or why it refused (`screen::login`).
    LoginTyped,
    /// A process on `screen.sock` that isn't Codync's: the host refused a helper, or a helper refused a host
    /// (`screen::peer`): `side`, `reason`, `platform`, `count`.
    ScreenPeerRefused,
    ComputerCapability,
    /// Bots lost Use the computer, once, where Remote screen had kept them off (`screen::once_off`): `bots`.
    ComputerUseTurnedOff,
    /// A bot's `computer` call was refused before it ran because computer use is off here (`screen::computer`):
    /// `reason`, `backend`.
    ComputerRefused,
    /// A bot's own browser (`browser`): switched `on` or off, the program downloaded, one opened, closed, a call refused
    /// before it ran, and what a bot kept in it deleted by the user.
    BrowserSwitched,
    BrowserInstalled,
    BrowserStarted,
    BrowserTabClosed,
    BrowserClosed,
    BrowserRefused,
    BrowserInspected,
    BrowserShared,
    BrowserPreferences,
    BrowserWatched,
    BrowserTakenOver,
    BrowserHandedBack,
    BrowserUserAsked,
    BrowserDataDeleted,
    /// An agent that runs either on its own CLI or on the registry build started for a bot, a one-shot, the model
    /// list or a sign-in (Antigravity: `agy acp` or the `antigravity-acp` build): `agent`, `server`
    /// (`cli`/`registry`, `none` when no candidate started for a bot or one-shot) and, unless on the CLI, `fallback`
    /// (why not the CLI: [`Fallback`](codync_agent::backends::antigravity::Fallback)), and `cli_moved` when the
    /// `agy` checked before had been replaced, removed or put behind another. Usage readings aren't counted.
    AgentServerStarted,
    /// Whether advertised Codex speed choices made it to the model picker. No model or login.
    CodexSpeedListed,
    /// A Turbo-mode Antigravity launch, for a bot's own turns or a side question (`work`: `bot`/`side`), started,
    /// failed, or was refused before prompt dispatch (`outcome`: `started`/`failed`/`refused`; `error` or `reason`,
    /// never content or paths).
    TurboLaunch,
    /// Once, on the first start of a host without Codync's former Antigravity Bypass permissions
    /// (`agent::bypass_to_turbo`): how many saved bots (and their threads' setting) went on as Turbo (`turbo`) and how
    /// many bots moved to Antigravity's Default mode because Turbo can't run for them (`default`). Counts only.
    BypassMigrated,
    /// Memory's revision moved since a session last heard it (`chat::memory::change_notice`): `outcome` `sent` (one
    /// line naming the files) or `unchanged` (nothing it sees changed, nothing said); `held` when a session taken
    /// up again kept what it heard over its older instructions (`chat::memory::reopened`, fixed in 2.57.1).
    MemoryNotice,
    /// A warm patch went out with a turn's message (`agent::bot::turn`): `agent`, `kind` (`prompt::PatchKind`). Once
    /// per patch.
    WarmPatch,
    /// A bot's own folder became a git repository that keeps its versions (`agent::versions`).
    OwnFolderVersioned,
    /// Saving a version of a bot's own folder failed (`stage`).
    OwnFolderSaveFailed,
    /// A bot's agent summarized its chat by itself, mid-turn at its context limit (`agent::bot::compaction`); every
    /// compaction Codync starts is a `rebase`.
    ContextCompacted,
    /// Codync rebased a bot's chat (`agent::bot::rebase`): `agent`, `cache`, `cause`, `via`, `reasons`, `outcome`,
    /// and `held` when skipped.
    Rebase,
    /// A compaction Codync ran with the agent's command failed, or the agent never showed it summarized, or Claude
    /// Code's compaction left no summary (`reason`: `analytics::CompactionFailure`).
    ContextCompactionFailed,
    /// A full chat is offered a new conversation, as compacting it again wouldn't help (`reason`: `LoopGuard`).
    ContextRolledOver,
    /// A conversation compacts at a larger size than the user's, which its summaries left too little room for.
    CompactSizeRaised,
    UsageReadFailed,
    /// An agent's usage reading stopped where it was expected to, once per run and reason (`reason`: `no_command`,
    /// `signed_out`): not a failure.
    UsageReadSkipped,
    /// An agent's model list read from the agent (`agent::auth::model_cache`): `background` when a kept list answered.
    ModelListFetched,
    /// An agent login's MCP servers read from the agent (`agent::mcp_status`): `outcome`, `reason` when it failed
    /// (`unavailable` / `failed`), `servers`, `account_servers`, `background`, `seconds`.
    AgentMcpRead,
    SessionReset,
    /// A completed Claude task tool returned no readable checklist change. No task data.
    ClaudeChecklistUnreadable,
    /// The user rewound a chat to one of their messages (`agent::bot::rewind`): `outcome` (`rewound` / `failed` with a
    /// `reason`), `folder` (`kept` / `restored` / `unavailable` / `failed`), `removed` entries, `stopped` a turn.
    ChatRewound,
    PermissionAnswered,
    /// A request was too big for its approval card, which says how much it leaves out (`agent`).
    ApprovalCut,
    /// An approval card stands alone: its agent didn't say which call it is about, and none could be told apart
    /// (`agent`, `reason`: `no_call`, `ambiguous`).
    ApprovalUnmatched,
    /// A call a script made (OpenCode's Code Mode) asked for approval (`agent`, `told`: `call` / `change` / `action` /
    /// `script`, how much of it the agent said).
    ApprovalInScript,
    DecisionAsked,
    DecisionAnswered,
    /// The answer to a choice card waited for a turn of its own (`why`: `chat::decision::AnswerWait`).
    DecisionAnswerWaited,
    /// The user took back an answer the asker didn't have yet, so its card asks again.
    DecisionReopened,
    /// A choice card stopped waiting unanswered (`reason`: `chat::decision::Expiry`).
    DecisionExpired,
    /// The user's choice was saved but its tool call had already stopped waiting.
    DecisionFailed,
    /// An agent's own question (`elicitation/create`) got its reply (`action`; why it was declined: `reason`).
    ElicitationReplied,
    ReactionAdded,
    HandoffAnswered,
    RoutineSaved,
    RoutineToggled,
    RoutineDeleted,
    RoutineRun,
    RoutineRetried,
    /// A matching webhook delivery `enqueue` refused (`reason`: `Refused::code`, `queued`: runs waiting).
    RoutineWebhookRefused,
    /// A routine run failed because its agent needs the user (`setup`: `sign_in`, `install`), so the routine waits
    /// for it instead of trying again: `agent`, `probe` (a fire let through to look again that failed the same way)
    /// and the run's `attempt`.
    RoutineWaitingForSetup,
    /// A routine waiting for its agent runs again (`via`: `signed_in`, `answered`, `user`, `installed`,
    /// `agent_changed`), after `hours`, having skipped `skipped` scheduled fires.
    RoutineSetupResumed,
    /// A run's outcome couldn't be reported in its bot's chat (`error`: `chat_deleted`, settled with nothing posted; else
    /// `errors::cause`, tried again), once per run as it starts failing.
    RoutineReportFailed,
    /// The host paused a routine at start because croner can no longer read its stored cron (`error`:
    /// `illegal_characters`, `component`, `no_occurrence`, `time_zone`, `other`).
    RoutineScheduleUnreadable,
    /// A script workflow's run failed because its `workflow-script` child gave no reply (`reason`:
    /// `workflows::script_child::ChildEnd::code`; `signal` on a crash). `crashed` with `signal` 6 is the child
    /// aborting under its memory cap as the async runtime's threads started (fixed in #784).
    WorkflowScriptFailed,
    /// Reconstruct a script after restart or idle eviction (outcome only).
    WorkflowBudget,
    WorkflowWorktree,
    WorkflowReplayed,
    /// Final result of one scripted agent call, excluding schema retries.
    WorkflowStepRan,
    /// Whether the host accepted a request to retry a workflow step.
    WorkflowStepRetried,
    /// Opening a workflow step transcript, excluding pagination and refresh.
    WorkflowActivityOpened,
    /// Computer-wide workflow agent limit: saved, invalid or failed.
    WorkflowLimitChanged,
    /// Local model name changes and workflow preflight outcomes.
    WorkflowModelsChecked,
    /// Static preview requested on workflow detail (shown, partial or invalid).
    WorkflowScriptPreview,
    /// A workflow's script wasn't saved, or its save took the steps off the canvas (`problem`:
    /// `workflows::graph::Problem::kind`, `condition_left_canvas`, `left_canvas`, `other`).
    WorkflowScriptSaveFailed,
    WorkflowScriptSubmitted,
    /// Creation of a workflow file (outcome only).
    WorkflowFileCreated,
    WorkflowFileMoved,
    WorkflowSharedRun,
    WorkflowProjectReviewed,
    /// Preview or approval of a registered file.
    WorkflowFileReviewed,
    WorkflowComposition,
    NativeWorkflowSeen,
    /// A script step's reply didn't match its schema (`asked`: `once`, so its bot is asked again, or `again`, so the
    /// step failed).
    WorkflowStepMismatched,
    /// A run of a canvas ended with no step but its trigger (`source`: `workflows::model::RunSource`).
    WorkflowRunEmpty,
    /// A bot chain without the user paused near its agent's usage limit and left the user a Continue notice (`via`:
    /// `chat::team::limit::Via`, `hops`: handoffs into the chain).
    ChainPaused,
    /// The user continued a paused chain (`continueChain`).
    ChainContinued,
    /// `send_message` sent a request (`hops`: handoffs into its chain, `agent`: the sending bot's agent).
    BotMessageSent,
    /// A turn held by somebody's words sent `send_message` to an agent nothing can hold to a level (`to`: `session`,
    /// `cloud`, `elsewhere`): it went, since they were that agent's own (`outcome` `asked_back`), or it didn't
    /// (`refused`). `agent`: the sending bot's agent.
    BotMessageHeld,
    /// What one side of a conversation asked another ended (`state`: `answered`, `passed`, `failed`; `reason`: why it
    /// failed, `store::rounds::Reason`, of which `lost` must stay zero (Bug fixes dashboard); `underWay`: work was left
    /// between it and its answer for a while; `endedThread`: whoever has a thread work asked it, and that work was over by
    /// then) (`chat::rounds`).
    QuestionEnded,
    /// The user stopped a request while its recipient took it up, so its turn didn't run (it ran anyway before 2.62.0).
    BotRequestStoppedStarting,
    /// A message (`send_message` to a bot or between threads, `add_task`, a letter from another computer) was
    /// refused because its chain already went as far as the receiving bot's `limits.conversationRounds` (`limit`).
    ConversationRoundsLimited,
    /// The user wrote in two bots' conversation.
    ConversationMessaged,
    /// A session that may begin as a fork opened: a conversation's, a room's or a thread's (`kind`:
    /// [`SessionKind`](super::SessionKind); `start`: [`SessionStart`](super::SessionStart),
    /// `agent`).
    SessionStarted,
    /// A conversation between two sides opened (`kind`: `bot_bot`; `other`: `local`, `computer`, `app`, `session`,
    /// `cloud`; `level`: what its first side session runs at) (`team::conversation::between`).
    ConversationStarted,
    /// A round of a conversation opened (`kind`; `by`: what its first turn is for, `store::rounds::Cause`; `level`)
    /// (`chat::rounds`).
    RoundOpened,
    /// A round was over (`kind`, `level`; `turns`: its sides'; `how`: `settled`, `stopped`; `topic`: whether a side named
    /// what it was about; `conclusions`: what its sides handed home; `originals`: what went home as it came, since its
    /// side handed on nothing of it).
    RoundSettled,
    /// Private report submission (outcome only, no text, topic, task or identity).
    ConclusionSubmitted,
    /// Source delivery couldn't be recorded in the conversation.
    ExchangeRecordFailed,
    /// A thread's message in a conversation went out without the thread's name, which the clients read as a deleted bot.
    ThreadMessageUnnamed,
    /// Something of a conversation went to the chat that opened it (`home`: `chat`, `thread`; `how`: `quiet`, read when
    /// that works next; `now`, which wakes it; `original`, in the words it came in, since the side handed on nothing;
    /// `failed`, no side could read it; `level`) (`store::rounds::records`).
    RecordDelivered,
    /// What a chat hadn't read of its conversations went with it (`why`: `home_deleted`; `work`): must stay rare (Bug
    /// fixes dashboard).
    ConclusionLost,
    /// A turn of a bot's own chat (not a side session, a group's chat or a thread) started held below Allow (`level`;
    /// `source`: what started it): that chat is never held, so this must stay zero (Bug fixes dashboard).
    MainChatHeld,
    /// A side session's turn began (`kind`, `level`, `round`: 1, 2, 3, `4-9`, `10+`; `by`: `message`, `user`, `self`).
    ConversationTurn,
    /// `send_message` to a bot was refused because too many requests already waited to start (`queue`:
    /// `chat::team::requests::Full`, `agent`).
    BotMessageQueueFull,
    /// `send_message` to a bot was refused as sent outside a turn, though its sender's turn runs (`agent`): must stay
    /// zero (Bug fixes dashboard).
    BotMessageTurnLost,
    /// A bot's `save_progress` ended (`outcome`).
    RoutineProgressSaved,
    /// A bot's `follow_up` ended (`outcome`).
    FollowUpSet,
    /// A follow-up came due and its bot took it.
    FollowUpFired,
    /// A follow-up was dropped before it began (`by`).
    FollowUpCancelled,
    /// A bot's `add_task` ended (`outcome`).
    WorkAdded,
    /// A task of a bot's box ended (`outcome`).
    WorkFinished,
    /// A finished task that was reopened couldn't start (`reason`: `missing_folder`, `start`, `dispatch`; `stayedDone`:
    /// `true`), so it stayed done with its earlier result (Bug fixes dashboard).
    WorkResumeFailed,
    /// A thread called a tool only its bot's chat may call (`tool`): one its tool list still offered it.
    ThreadToolRefused,
    /// A task was moved, cut in, replaced, stopped, dropped or tried again (`how`), by the bot or the user (`by`).
    WorkSteered,
    /// Tasks that could start waited for the hourly look (`count`): the pass that should have started them missed them.
    WorkStartedLate,
    /// More of a bot's work took seats than its `maxThreads` (`cause`: `reopened`, the user wrote to a thread that had
    /// ended; `dispatch`, a dispatcher pass seated work past it, the bug fixed in 2.55.0), with how many past it (`over`).
    WorkOverCeiling,
    /// Something came for a task that only waited for it, and others had its place by then: it is first in line for the
    /// next one (`agent`).
    WorkWaitsForSeat,
    /// The usage guard held a task back near its agent's usage limit, or the user started one anyway (`action`,
    /// `agent`).
    UsageGuard,
    /// At host start, worktrees no task knew any more went, their work merged (`removed`).
    WorktreesTidied,
    /// Projects were added to a bot (`count`), by any client or tool (`hub::projects`).
    BotProjectAdded,
    /// Projects were taken off a bot (`count`).
    BotProjectRemoved,
    /// At host start, once: bots that worked in a project moved to their own folder, the project kept (`count`).
    BotProjectsMigrated,
    /// At host start, once: bots that moving home had stamped `sharedMemory: false` use "yours" again (`count`).
    SharedMemoryUnstamped,
    /// The user turned a bot's project agent settings on or off (`on`, `via`: `offer` | `settings`, `files`: how many
    /// the project has, `agent`; `agent::project_settings`).
    ProjectSettingsSet,
    /// A bot got a default project with agent config of its own, and its chat offers to use it (`files`).
    ProjectSettingsOffered,
    /// At host start, once: bots with a project that has agent config started using it (`count`).
    ProjectSettingsMigrated,
    /// A project file couldn't be linked into a bot's folder (`reason`: `permission` | `other`).
    ProjectSettingsLinkFailed,
    /// An account's slot couldn't be given the user's setup, so its agent didn't start (`agent`, `reason`:
    /// `permission` | `other`).
    LoginProfileSetupFailed,
    /// A server of a project's `.mcp.json` didn't start for a bot's chat (`stage`: `start` | `exit`).
    ProjectMcpFailed,
    /// A Claude Code hook failed in the chat of a bot that uses its project's settings (`event`: Claude Code's name for
    /// what it ran on; `reason`: `bot_folder`, it looked for a file in the bot's folder, the bug fixed in 2.65.0;
    /// `not_found`; `other`; `project_settings::hook_failed`).
    ProjectHookFailed,
    /// A connector a bot has on went without in its chat (`stage`: `missing`, its command isn't on this computer;
    /// `credentials` | `start`, `codync-host mcp local` couldn't start it; `runtime`: `docker` | `npx` | `uvx` | `dnx`
    /// | `custom`; on `missing`, `program`: `name` | `path` | `drive_relative`, the last a Windows command split with
    /// POSIX rules, #1267, fixed in 2.65.0; `market::unavailable`).
    ConnectorUnavailable,
    /// A remote connector's sign-in ended on its own, so it shows as signed out until the user signs in again
    /// (`connector`: catalog name or `custom`; `reason`: `no_refresh_token` | `revoked` | `unregistered` | `keeper`;
    /// `market::oauth::end`). `no_refresh_token` on a server that offers `offline_access` was fixed in 2.62.0.
    ConnectorSignInEnded,
    /// What a remote connector's server answered changed (`market::health`): `state` `ok` | `rejected` | `failed`,
    /// `from` the state before (null: nothing recorded), `status` the HTTP status, `connector` catalog name or
    /// `custom`. `from` `rejected` to `ok` is a server taking the same credential back (a Reconnect clears the record first).
    ConnectorHealthChanged,
    /// A task's turn couldn't go on until the user signs in to its agent, so it waits for them (`agent`, `source`).
    WorkNeedsSignIn,
    /// A new bot's agent said it isn't signed in, so its chat asks to sign in before the first message (`agent`;
    /// Codex on a config provider that needs no ChatGPT login wrongly said so, fixed in 2.58.1).
    SignInAskedBeforeFirst,
    /// An agent's sign-in card went by itself, as nobody needed the sign-in any more (`agent`: the card's; `stage`:
    /// `switched` when its bot's agents changed, `recovered` for a fallback once an agent above it takes the turns again,
    /// `over` when its thread's task ended, `answered` when its bot answered with the card still there after such a
    /// change, which is bug #1118, fixed in 2.64.3, `left` when the host found it as it started, which an older version
    /// never let go: bug #1861, fixed in 2.67.1).
    StaleSignInCard,
    /// A turn worked on a login Codync showed as signed out although its check said signed in, because a prompt was refused
    /// before (`agent`). Bug: every sign-in done in a terminal outside Codync read signed out until then (#1635).
    SignInOverruled,
    /// A new bot's sign-in check before its first message didn't run its agent (`agent`; `reason`: `own_command`, the
    /// bot runs a command of its own, not the agent's CLI or build; `not_downloaded`, the agent's registry build isn't
    /// on the computer yet). Until 2.65.0 both ran the agent's CLI or build, downloading a missing build.
    SignInCheckSkipped,
    /// A login set aside for an agent's sign-in was settled (`agent`; `outcome`: `replaced`, `put_back` when the sign-in
    /// saved none, `stuck` when it couldn't be moved back). Through 2.66.1 a sign-in that failed left `WorkBuddy`'s own app
    /// signed out, and each one left a copy of the login behind (#369).
    SavedLoginSettled,
    /// A bot's agent refused a folder it doesn't trust (Cursor's "Workspace Trust Required"), so a card asks the user
    /// whether it may (`agent`, `place`: `chat` or `thread`). Bug: every untrusted folder failed to start, fixed in
    /// 2.65.0; the turn's failure category is `folder_untrusted`.
    FolderTrustAsked,
    /// The user trusted the folder on that card (`agent`, `place`).
    FolderTrustGranted,
    /// The user said Not now on that card (`agent`, `place`).
    FolderTrustDeclined,
    /// A request card closed with no answer (`kind`; `reason`: `market::requests::over::Why`; for `age`, `connected`:
    /// whether its connector worked for the bot all the same).
    ConnectionRequestExpired,
    /// A request card's answer didn't complete it (`connectorRequestFinish`; `kind`, `source`: `chat`, `thread` or
    /// `group`, `error`). Bug: through 2.67.0 `actor_gone` for every card in a thread whose work had ended.
    ConnectionRequestFailed,
    /// The user looked at a thread they started whose dot was white or red, so it went on every device (`dot`:
    /// `unread`, `failed`).
    ThreadSeen,
    /// A thread a bot started ended a turn, failed or replied, and alerted no one, as only the user's own threads do
    /// (`kind`: `done`, `failed`, `needsInput`).
    ThreadAlertSkipped,
    /// A notification went to a phone (`kind`; `source`: what it was news of; `level`: the one that decided).
    AlertPushed,
    /// A turn's "Task complete" wasn't sent because a choice card that turn raised still waits and its "Response
    /// needed" already went (both arrived before 2.62.0; `kind`: `done`; `reason`: `cardWaits`).
    AlertSkipped,
    /// A phone or desktop app's `hello` got no `welcome` (`reason`: `unsupported_version`, an app from before the
    /// X-Wing handshake; `malformed`; `bad_signature`; `platform`), once per device and reason per UTC day.
    ChannelHandshakeFailed,
    /// A push's sealed text was over its budget, so part of it was left out (`cut`: `faces`, or `body` when even
    /// without the faces it was too long).
    PushTrimmed,
    /// A computer refused this app's encrypted channel for a version (`needs`: `host`, a computer from before the
    /// X-Wing handshake; `app`, this app is below the computer's `minApp`). Reported by the desktop through `track`,
    /// and by iOS and Android themselves.
    ChannelVersionRefused,
    /// A Codync Cloud computer stayed behind this app's `minHost` for the whole wait for its update (10 minutes while
    /// connected, #802): the app stopped showing it as updating. Desktop through `track`, iOS and Android themselves.
    CloudUpdateStalled,
    /// The desktop's channel to a Codync Cloud computer gave up on its relay socket (`cause`: `silent`, nothing heard
    /// past its heartbeat's limit; `wake`, dropped when the computer woke from sleep, #1459). Desktop through `track`.
    RelaySocketDropped,
    /// The desktop window took in a change over 5 s after it came (`seconds`).
    WindowFellBehind,
    /// A thread's pull request was looked up and came out otherwise than its last look (`outcome`: `found`, `none`,
    /// `no_gh`, `signed_out`, `not_github`, `failed`; `source`: `reported`, `known`, `branch`; `state`).
    ThreadPrChecked,
    /// Work a thread's agent reported running in the background, or its turn left running detached (`other`), began or
    /// ended (`agent`, `kind`: `shell`, `workflow`, `monitor`, `other`; `outcome`: `started`, `completed`, `failed`,
    /// `stopped`).
    ThreadBackground,
    /// A call got a second card in its turn: the agent sent `tool_call` again for one that had ended (`agent`).
    ToolCardRepeated,
    /// The host ended a subagent's calls its agent never ends itself (`agent`, `when`, `steps`).
    SubagentStepsClosed,
    /// A Codync tool call shown by its tool's own name, as no sentence matched it (`reason`, `server`, `tool`; never its arguments).
    ToolTitleFallback,
    /// A thread's agent, or one in a bot's chat, began a turn by itself (`agent`, `chat`).
    ThreadAgentTurn,
    /// An agent began a turn by itself that no chat shows (`agent`, `why`).
    OwnTurnUnshown,
    /// A message of the user's still waited as the agent began its second turn by itself in the running one (`agent`,
    /// `chat`): turns of its own go ahead of it.
    OwnTurnBeforeMessage,
    /// An agent told to stop in two rounds it began after the user's Stop began a third (`agent`): that didn't end its goal.
    OwnTurnAfterStop,
    /// The user pressed Stop again, in a turn the agent began by itself right after a Stop pressed between two (`agent`,
    /// `goal`): that one was lost.
    StopBetweenRoundsLost,
    /// The host's request for a thread's report (`settling`): asked, and what came of it (`action`: `asked`, `hung`,
    /// `reported`, `no_report`, `ended`, `background`, `overdue`; `why`: `no_text`, `background_ended`,
    /// `background_stopped`, `detached_ended`, `question_taken_back`, `invalid`; `agent`).
    ThreadSettled,
    /// A working task's thread was found in no phase: nothing would ever move it, a bug (`agent`, `found_by`: `idle`,
    /// `sweep`, `watchdog`).
    ThreadPhaseInvalid,
    /// An agent's `send_message` finished (`destination`, `outcome`).
    MessageRouted,
    /// A task was given new words (`update_task`, `thread_update`): what they did (`state`: `waiting` | `working` |
    /// `ended`) or why not (`error`), who gave them (`by`: `chat` | `fork` | `app`), whether a new title came along
    /// (`title`: `none` | `set` | `users`, which stays), whether the bot and the thread had talked since its last words
    /// (`talked`) and the thread was handed something of that itself (`concluded`), and `kind`.
    WorkUpdated,
    /// A thread sent another thread of its bot a message (`send_message` there), or was refused.
    ThreadMessaged,
    /// A message crossed trust domains (`from`, `to`: `local` | `app` | `session` | `cloud`; `via`: `tell` |
    /// `message_bot` | `thread_send` (an outside party's `send_message` to a thread); `level`;
    /// `outcome`: `sent` | `refused` | `cant_hold`).
    CrossDomainMessage,
    /// A thread was told its changes would conflict with another thread's (`files`).
    ThreadOverlapNoticed,
    /// Looking for threads whose changes conflict failed for a thread (`stage`), once a host run.
    ThreadOverlapFailed,
    /// A `send` named a thread by its own id, not its bot and task (`taskId`): refused as an unknown bot.
    ThreadMessageMisrouted,
    /// Filling a new worktree failed at one file or folder (`stage`: `include`, `link`); the thread starts anyway.
    WorktreeFillFailed,
    /// A worktree whose task was over, untouched or merged, couldn't be removed (`reason`: `locked`, `unlink`, `move`,
    /// `git`), so it stays; sent again at each later look while it stays (Git before 2.31 left every one, fixed in
    /// #743).
    WorktreeRemoveFailed,
    /// A worktree whose task was over stays for another worktree inside it, whose work used to go with the folder
    /// (`reason`: `changes`, `commits`, `locked`, `agent`, `unread`); sent again at each later look while it stays.
    WorktreeHeldByNested,
    /// Programs a thread left running in its worktree (a sandbox, a dev server started through its shell) were
    /// stopped (`count`; `when`: `task_end`, `removal`) (`work::leftovers`).
    OrphanDevServersStopped,
    /// An app opened a task's details (`taskWords`): what it was handed out with and what was said since (`kind`,
    /// `status`, `later`: how many times).
    TaskWordsShown,
    /// A bot's `recall_task` finished (`outcome`), looking up one task, a query or the latest (`by`).
    WorkRecalled,
    /// Threads that last ended longer ago than the user keeps them were deleted (`count`, `days`) (`work::archive`).
    ThreadsDeleted,
    /// An app listed a page of older threads (`count`, `more`, `first`: the first page) (`olderThreads`).
    OlderThreadsListed,
    McpClientCreated,
    /// The access rules were made from the settings before them, once (`access::migrate`): rows by kind and level.
    AccessMigrated,
    /// The access rules changed (`setAccessRules`, `setNetworkRules`, `setAssistants`): rows by kind and level.
    AccessRulesChanged,
    McpClientRevoked,
    McpCall,
    McpThreadLaunched,
    /// A task of the MCP Tasks extension (`chat::team::control::tasks`): created, its end polled, a choice answered,
    /// cancelled, or a cloud stream of tasks opened.
    McpTask,
    /// The user wrote to a task's thread (`chat::work::thread`): whether it reopened the task, and whether it waits.
    WorkMessaged,
    /// The user switched the model one of their threads runs on (`setThreadModel`, `chat::work::thread_model`).
    ThreadModelSwitched,
    /// The user changed one of their threads' permissions, Fast mode or compaction (`setThreadOptions`).
    ThreadOptionsSet,
    /// The user renamed one of their threads (`renameWork`, `chat::work::rename`).
    ThreadRenamed,
    /// The watchdog found one of a bot's own tasks looking stuck (`signal`) and woke the bot, reminded the user of a
    /// card, or let it be (`action`, `reason`) (`chat::work::watch`).
    WatchdogFlagged,
    /// What a fork's look at a turn that seems stuck came to (`outcome`: `told` its home, `fine`, or, with nothing handed
    /// on, its last words (`said`), that it `acted`, or that nobody looked (`failed`)).
    WatchdogLooked,
    /// Nobody more got a turn in a group since the user wrote: its `limits.groupRounds` or `groupReplies` was reached
    /// (`limit`, `at`).
    GroupTurnLimited,
    /// Everybody asked to answer a message of the user's on a page had their turn (`chat::rounds::panel`).
    GroupAnswered,
    /// A bot's words on a page name another one there with @, which wakes nobody (`chat::rounds`).
    StrayMention,
    /// A turn in a room was shown that messages held further than it are there, not their words (`count`)
    /// (`chat::group::count_withheld`).
    RoomWordsWithheld,
    /// A bot's dreaming or the lead's scheduled check-in waited: its plan was past its `limits.backgroundNearLimit`
    /// (`work`: `dream`, `check_in`; the watchdog's wait is `watchdog_flagged` with `reason: near_limit`).
    BackgroundWaited,
    /// A one-shot job moved past the first agent of its bot's list (`work`, `agent`: that first one, `to`: who
    /// answered, `outcome`).
    JobFellBack,
    /// A bot's `start_dev_server` ended (`outcome`).
    DevServerStarted,
    /// A dev server ended (`by`).
    DevServerStopped,
    /// A person acted on a dev server (`action`).
    DevServerAction,
    /// A bot left a server running through its own shell, not `start_dev_server`.
    DevServerDetected,
    VoiceCallStarted,
    VoiceCallFinished,
    /// How one engine of a call fared (time to ready, reconnects, a phase stuck, failure).
    VoiceCallQuality,
    /// A transcription or a text to speech request failed; one that worked reports nothing.
    VoiceRequestFailed,
    /// Google lists a live Gemini model without saying how it is used, so calls can't pick it.
    VoiceModelLeftOut,
    /// A desktop window's crashed page loaded again, or crashed too often and stays down.
    WindowRecovery,
    /// The desktop chat window sat at its minimum with its page below the floor (the composer cut off): measured again.
    ChatWindowPageShort,
    /// A disconnected SSH computer's connection attempt reached a step it no longer shows (desktop).
    SshStepAfterDisconnect,
    /// An SSH computer stopped connecting, once per change of why: away, its host gone quiet, or never installed (desktop).
    SshConnectProblem,
    /// An SSH sign-in left the key exchange to this computer's ssh, with no post-quantum one put first (desktop).
    SshKexGap,
    /// An agent's install or sign-in terminal gave up, and why (desktop; the phones send it themselves).
    SetupTerminalFailed,
    /// A tap on a computer's heading in the bot list; the desktop sends Reconnect on an offline one.
    ComputerHeadingTapped,
    RemoteScreenOpened,
    /// A viewer's screen session ended (`screen::watch_viewer`).
    RemoteScreenFinished,
    ScreenTakenOver,
    ConnectorInstalled,
    /// `installConnector` failed: its `error` category, never the message.
    ConnectorInstallFailed,
    /// An app card's sign-in couldn't start (`composioConnect`; `error`: `no_key` when this computer has no Composio
    /// key). Bug: through 2.67.0 a bot's `request_app` posted such a card on every computer without one (#1907).
    AppConnectFailed,
    ConnectorsImported,
    BotsImported,
    BotsExported,
    ConnectorRemoved,
    ConnectorUpdated,
    ConnectorSigninStarted,
    /// An installed connector's page opened (`connectorDetails`): `source`, `signIn`, `needsReconnect`, `tools`
    /// (whether its fresh start listed them).
    ConnectorDetailsOpened,
    SkillInstalled,
    SkillRemoved,
    SkillWritten,
    /// A manager bot's `create_bot` or `update_bot`.
    TeamManaged,
    /// A computer call found another session's turn holding the computer (the computer lock).
    ComputerLockWaited,
    /// A bot's `publish_artifact`.
    ArtifactPublished,
    /// A bot's `send_file` with text: a message that carries a voice note.
    VoiceNoteSent,
    /// A bot's `send_file`, posted or refused (`outcome`, `error`), from its own chat, a group or a thread (`source`).
    FileShared,
    /// A voice note played from its start, or failed to (`outcome`).
    VoiceNotePlayed,
    /// A dictation a message box showed is over (`outcome`, `during`, `engine`).
    DictationEnded,
    /// A press meant for the button Call took the place of started no call (`replaced`).
    CallPressIgnored,
    /// Dictation's open microphone delivered its first sound late (`delay_ms`, `pill_shown`).
    DictationSoundLate,
    /// On-device speech ended, or couldn't start, in a dictation or a call (`use`, `engine`, `outcome`, `error`).
    OnDeviceSpeech,
    /// A language's speech model was downloaded for it (`engine`, `outcome`, `error`, `seconds`).
    SpeechModelDownload,
    /// A shared PDF or text file shown in the app, or why it couldn't be (`kind`, `outcome`).
    FilePreviewOpened,
    /// A bot's `send_message` or `send_file` with `reply_to` (`tool`), quoted or sent without it (`outcome`).
    BotQuoted,
    /// A bot's message, reaction, file, card or a press on a card that its bot's actor didn't take in time, taken back
    /// so it never happens later (`tool`, #1117).
    BotSendWithdrawn,
    /// A Codync tool call whose MCP server got no answer from the host it had reached (`server`): it may have been done.
    ToolCallUnanswered,
    CredentialSaved,
    /// Every saved credential deleted, for a computer whose key is gone (`outcome`).
    CredentialsReset,
    AgentSetupStarted,
    /// An install (or Codync's Node.js) or a terminal sign-in (`loginMode`) ended, with or without a client watching
    /// (`step`, `outcome`, `agent`).
    AgentSetupFinished,
    /// A bot's terminal opened (or shown again) in its folder.
    BotTerminalOpened,
    AgentSignedIn,
    /// A login profile was added, renamed or removed, or got its keys (`action`); never its name, who it signs in or
    /// its variables.
    LoginProfileChanged,
    SettingChanged,
    /// The desktop app's ask before Reach from anywhere turns on for a computer in no account.
    ReachAccountAnswered,
    ContinuedWithoutAccount,
    JoinOfferAnswered,
    /// The user gave Codync Cloud the key to their own account with a cloud provider (desktop; phones send their own).
    CloudKeySaved,
    /// The user created a Codync Cloud computer on one of their providers (desktop; phones send their own).
    CloudComputerCreated,
    /// The user opened a cloud provider's free plan from its key sheet (desktop; phones send their own).
    CloudOfferOpened,
    /// The user renamed a Codync Cloud computer (desktop; phones send their own).
    CloudComputerRenamed,
    /// The user deleted a Codync Cloud computer (desktop; phones send their own).
    CloudComputerDeleted,
    /// The user removed their key for a cloud provider from Codync Cloud (desktop; phones send their own).
    CloudKeyRemoved,
    /// The user deleted a Codync Cloud computer's snapshots (desktop; phones send their own).
    CloudSnapshotsDeleted,
    /// The user added a machine already in their provider account as a Codync Cloud computer (desktop; phones send
    /// their own).
    CloudComputerImported,
    /// An added cloud computer's setup moved the bots of the host it ran before to Codync's (`codync-host import
    /// --moved`).
    CloudBotsMoved,
    /// A Ko-fi invitation (desktop and terminal UI only; at 3, 30 and 90 active days) was shown; on the desktop, then
    /// opened or dismissed.
    KofiInviteShown,
    KofiInviteAnswered,
    /// The notice that a bot would keep two memories (its harness's own and Codync's), answered: turned on or not.
    MemoryBothOnAnswered,
    /// An important release's highlights were on screen (docs/features/whats-new.md; desktop and terminal UI here,
    /// phones send their own).
    WhatsNewShown,
    /// A save would have overwritten an edit undone while that save was in flight.
    SettingsUndoPreserved,
    /// The desktop's notch message field lost an IME composition to a stale re-render (#761).
    IslandCompositionReset,
    /// The desktop's notch card for a finished turn that said nothing left out the chat's older message (#588).
    IslandOldReplyLeftOut,
    /// A message's right-click or hover Copy on the desktop: the selected text or the whole message (#758).
    MessageCopied,
    /// A row of a desktop text field's right-click menu was picked (#846).
    TextMenuUsed,
    /// Another agent's models were looked at in a conversation's model panel, and one was picked or not (#1605).
    AgentBrowsed,
    /// A paste into a terminal of the desktop's ended; `ignored` is #1634, Ctrl+V sent on as a control character.
    TerminalPasted,
    SpellingDictionaryDownload,
    /// The message box over an artifact opened out of its button on the desktop, or folded back into it.
    ArtifactBoxToggled,
    /// The desktop's details panel was split into two panes or joined, and took the conversation's place or gave
    /// it back; a page was opened in its Browser tab.
    PanelSplit,
    PanelMaximized,
    PreviewOpened,
    /// A plan thread's plan shown in the desktop's panel tab (phones send their own).
    PlanViewed,
    /// A plan thread's plan opened as a tab of the desktop's panel, or found no tab for it.
    PlanTabOpened,
    /// In a low desktop window More took the place of four of the rail's pages; one was opened from it.
    RailMoreShown,
    RailMoreUsed,
    /// Group by computer or Group by status was switched on the desktop's Bots or Threads list.
    ListLayoutChanged,
    /// A folded Threads heading showed a coral mark: whose thread gave it and whether bot threads' status shows.
    ThreadsHeadingMark,
    /// A desktop reply showed a `**` as it is: a bold that failed to pair up.
    MarkdownMarkerShown,
    /// A desktop settled approval line's outcome ran past the line.
    ApprovalOutcomeOverflow,
    /// A text of the desktop's window ran past the button or title it stands on.
    TextOverflow,
    BotDragRefused,
    /// A new group chat on the desktop where several computers could have it: made, failed, or what stood in the way.
    GroupPlaced,
    /// The Bots list's Hidden section was folded or unfolded; a hidden bot was shown again from the list or the palette.
    HiddenSectionToggled,
    BotUnhidden,
    /// A desktop app or terminal UI picked how much it notifies (`level`).
    NotificationLevelSet,
    /// A desktop system notification was clicked, opening its chat.
    DesktopNotificationOpened,
    /// Windows settings blocked a desktop toast (`hresult`: `0x803E0111` or `0x803E0114`), once per run and HRESULT.
    NotificationsBlocked,
    /// Show routine runs (Settings → Chat) was switched on this device.
    RoutineRunsShown,
    /// Show in menu bar (Settings → General → System) was switched on a Mac.
    MenuBarIconShown,
    /// A bot's fallbacks (or its threads') were put in another order in its settings form (`via`).
    FallbackReordered,
    /// A Codync Cloud computer's host started: how its keeper stood, and whether its agents could still use sudo.
    CloudKeeperChecked,
    /// A Codync Cloud computer's host, idle long enough, asked the cloud to put it to sleep (`remote::managed`).
    CloudSleepAsked,
    /// A paired phone asked to add this computer to its account, and the computer answered.
    JoinFromPhoneAnswered,
    /// Advertising on the local network failed, so a computer in no account can't be found at a new address.
    DiscoveryFailed,
    HostUpdateInstalled,
    /// An update the host scheduled (automatic, the cloud's, a device's) or ran from a terminal installed or failed,
    /// and where it stopped (`update::take_finished`).
    HostUpdateFinished,
    /// The desktop app's own update (electron-updater) failed: its check, download or install (desktop).
    AppUpdateFailed,
    /// `networkCreate` or `networkJoin`: this computer is in a network of the user's computers.
    NetworkJoined,
    NetworkChanged,
    /// A network step failed (`NetworkStage`): starting a node, a letter, or a `network*` call.
    NetworkFailed,
    /// Stop took back a request still waiting for a computer that is away, so it never went.
    NetworkLetterTakenBack,
    /// The user was shown none of the bots of a computer of theirs: it is away, and nothing is known of it
    /// (`network::offers`): `computers`.
    NetworkBotsUnknown,
    /// This computer dropped its connections to the others on waking from a sleep they could outlive (`seconds`,
    /// `calls`) (`network::count_dropped`).
    NetworkConnectionsDropped,
    /// A bot's tool called another of the user's computers (`network::calls::ask`): `op`, `outcome`, how long, how much.
    RemoteCall,
    /// Another computer's call was answered here (`remote_work`): `op`, `outcome`, `failure`, `sandboxed`.
    RemoteCallServed,
    /// What a bot of another computer may do here changed (`remote_work::grants`): which grants, how many folders.
    RemoteGrantChanged,
    /// An allowed grant request gave nothing (`remote_work::requests`): `reason`.
    RemoteGrantRefused,
    /// A group another of the user's computers owns asked for a turn of a bot here (`chat::group::across`): `outcome`.
    GroupRemoteTurnServed,
    /// A bot of another computer was put in a group here, or left it (`chat::group::across::members`): `what`.
    GroupRemoteMember,
    /// The turn of a bot of another computer in a group here ended (`chat::rounds::away`): `outcome`.
    GroupRemoteTurn,
    /// A group another of the user's computers has can be read here, or not any more (`chat::group::across::reading`):
    /// `outcome`.
    GroupRemoteRead,
    /// The user or a bot here wrote in a group another of the user's computers has (`chat::group::across::writing`):
    /// `from`, `outcome`.
    GroupRemotePost,
    /// The user turned the sandbox of a bot's commands here off or back on (`remote_work`): `sandbox`, `allBots`.
    RemoteSandboxChanged,
    /// A `remote` tool call mixed up the two computers (`remote_work::home`): `kind`.
    RemotePathMixed,
    /// A bot's sandbox kept a copy's side on this computer from being read or changed (`remote_work::copy`): `does`.
    RemoteCopyHeld,
    /// Another computer's answer named folders that aren't plain paths, which were left out
    /// (`remote_work::computers`): `count`.
    RemoteFoldersDropped,
    /// A bot's grant on another computer was asked for or given up from here (`remote_work::requests`): `on`,
    /// which grants, `via`.
    BotComputerChanged,
    /// A thread started with its folder on another computer (`remote_work`): `where`.
    RemoteFolderUsed,
    /// A bot's mode didn't reach one of its sessions (`ApprovalsStage`): a thread, or a running turn's mode.
    ApprovalsSyncFailed,
    /// The user picked another mode while a turn ran (`outcome`: whether the turn took it, `analytics::MidTurn`).
    ModeSwitchedInTurn,
    /// *Stop and apply now*: a turn stopped to go on in the mode picked (`outcome`, `analytics::ModeApplied`).
    ModeAppliedNow,
    /// Nothing had come from a turn's agent for so long that a card said so (`outcome`, `analytics::SilenceEnd`).
    TurnWentSilent,
    /// A session opened on its agent's default model, the bot's stored one being refused and no longer listed; the
    /// stored model was cleared.
    BotModelDropped,
    /// A message the user queued behind a turn as the last host stopped went to its bot from the next host, or
    /// couldn't (`QueuedRestore`).
    QueuedMessageRestored,
    /// A card the agent's request left waiting as the last host stopped: its request came back to it on the next host,
    /// or it expired (`KeptCard`).
    CardKept,
    /// One of Codync's own actions a bot asked for (a dev server, a team change) went ahead by its mode or waited on a
    /// card (`OwnAction`, `Approved`).
    OwnActionApproval,
    /// One of Codync's own actions on its card moved on (`crate::actions`): `kind`, `outcome` (approved, denied,
    /// expired, done, failed) and whether a host that started since finished it (`restored`).
    StoredAction,
    /// A coding agent's session used its Network mailbox (`SessionAction`, with the agent's kind).
    NetworkSession,
    /// One of the account's cloud assistant apps was first seen here, renamed or forgotten (`AssistantAction`).
    AssistantClient,
    /// A cloud assistant or a session here called one of the Codync tools (`assistant_tool`: the tool and how it went).
    AssistantTool,
    /// `codync-host network setup` set up (or removed) one agent (`reported::SetupOutcome`).
    NetworkSetup,
    /// Error tracking (`errors`): a panic or an uncaught error.
    Exception,
}

impl Event {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::AppOpened => "app_opened",
            Self::WindowOpened => "window_opened",
            Self::ComposerPageupScrolledChat => "composer_pageup_scrolled_chat",
            Self::DraftFilesRestoreFailed => "draft_files_restore_failed",
            Self::ComposerFilesPasted => "composer_files_pasted",
            Self::HostStarted => "host_started",
            Self::AppQuit => "app_quit",
            Self::HostLoginStartFailed => "host_login_start_failed",
            Self::HostRestartedStuck => "host_restarted_stuck",
            Self::RelayConnectionDead => "relay_connection_dead",
            Self::RelayLinkRateLimited => "relay_link_rate_limited",
            Self::RelayHookSyncDeferred => "relay_hook_sync_deferred",
            Self::HostLogRotated => "host_log_rotated",
            Self::HostFellBehind => "host_fell_behind",
            Self::DatabaseUpgraded => "database_upgraded",
            Self::LocalTokenRejected => "local_token_rejected",
            Self::LoginPathUnreadable => "login_path_unreadable",
            Self::TurnKept => "turn_kept",
            Self::OrphanAgentsStopped => "orphan_agents_stopped",
            Self::HandoffRestoreFailed => "handoff_restore_failed",
            Self::BotActorMissing => "bot_actor_missing",
            Self::BotActorDied => "bot_actor_died",
            Self::BotHeldUp => "bot_held_up",
            Self::BotAgentReverted => "bot_agent_reverted",
            Self::OnboardingCompleted => "onboarding_completed",
            Self::ComputerAccessFinished => "computer_access_finished",
            Self::ComputerAccessResumed => "computer_access_resumed",
            Self::SignInStarted => "sign_in_started",
            Self::SignInFailed => "sign_in_failed",
            Self::DesktopAuthIssue => "desktop_auth_issue",
            Self::SignedIn => "signed_in",
            Self::SignedOut => "signed_out",
            Self::SecretNotKept => "secret_not_kept",
            Self::PairingCodeCreated => "pairing_code_created",
            Self::DevicePaired => "device_paired",
            Self::AccessRequestDenied => "access_request_denied",
            Self::DeviceRevoked => "device_revoked",
            Self::PhoneConnected => "phone_connected",
            Self::StarPromptAnswered => "star_prompt_answered",
            Self::LinkOpened => "link_opened",
            Self::LinkOpenFailed => "link_open_failed",
            Self::ScreenViewed => "screen_viewed",
            Self::RemoteScreenPaused => "remote_screen_paused",
            Self::ImagePreviewOpened => "image_preview_opened",
            Self::ImagePreviewAction => "image_preview_action",
            Self::ConnectorDetailOpened => "connector_detail_opened",
            Self::ConnectorConnectTapped => "connector_connect_tapped",
            Self::ConnectorConnectFinished => "connector_connect_finished",
            Self::ConversationFindOpened => "conversation_find_opened",
            Self::ConversationFindSearched => "conversation_find_searched",
            Self::QuoteOpened => "quote_opened",
            Self::OutsideThreadOpened => "outside_thread_opened",
            Self::PanelTabsDragged => "panel_tabs_dragged",
            Self::GroupTaskOpened => "group_task_opened",
            Self::ConversationOpened => "conversation_opened",
            Self::RequestsOpened => "requests_opened",
            Self::ConversationUnfolded => "conversation_unfolded",
            Self::RoutineNoticeOpened => "routine_notice_opened",
            Self::CreatedBotOpened => "created_bot_opened",
            Self::PlanNoticeOpened => "plan_notice_opened",
            Self::NeedsYouOpened => "needs_you_opened",
            Self::BotCreated => "bot_created",
            Self::BotUpdated => "bot_updated",
            Self::TurboLaunch => "turbo_launch",
            Self::BypassMigrated => "bypass_migrated",
            Self::BotsReordered => "bots_reordered",
            Self::LeadChanged => "lead_changed",
            Self::SectionRenamed => "section_renamed",
            Self::ComputerRenamed => "computer_renamed",
            Self::BotDeleted => "bot_deleted",
            Self::MessageSent => "message_sent",
            Self::MessageCitations => "message_citations",
            Self::MessageSteered => "message_steered",
            Self::StopCrossedMessage => "stop_crossed_message",
            Self::AgentCommandSent => "agent_command_sent",
            Self::AgentSkillUnlisted => "agent_skill_unlisted",
            Self::AgentSkillsRemarked => "agent_skills_remarked",
            Self::PluginSkillsChecked => "plugin_skills_checked",
            Self::AgentSkillsUnread => "agent_skills_unread",
            Self::AgentRegistryMissing => "agent_registry_missing",
            Self::AgentBuildInstalled => "agent_build_installed",
            Self::AgentToolsMissing => "agent_tools_missing",
            Self::SkillCommandSent => "skill_command_sent",
            Self::SkillChipRemoved => "skill_chip_removed",
            Self::CommandBubbleUnresolved => "command_bubble_unresolved",
            Self::PlanOpened => "plan_opened",
            Self::PlanOpenRefused => "plan_open_refused",
            Self::PlanSaved => "plan_saved",
            Self::PlanUnavailable => "plan_unavailable",
            Self::PlanWorkProposed => "plan_work_proposed",
            Self::PlanWorkAnswered => "plan_work_answered",
            Self::PlanWorkStarted => "plan_work_started",
            Self::SideAsked => "side_asked",
            Self::SideAnswered => "side_answered",
            Self::SideUnavailable => "side_unavailable",
            Self::SideCard => "side_card",
            Self::SandboxStarted => "sandbox_started",
            Self::CacheWarmingApplied => "cache_warming_applied",
            Self::SandboxStartFailed => "sandbox_start_failed",
            Self::SandboxLockRestored => "sandbox_lock_restored",
            Self::AppThreadAskWithoutSandbox => "app_thread_ask_without_sandbox",
            Self::SandboxSettingChanged => "sandbox_setting_changed",
            Self::SandboxHeldChanged => "sandbox_held_changed",
            Self::SandboxNetworkBlocked => "sandbox_network_blocked",
            Self::SandboxNetworkAnswered => "sandbox_network_answered",
            Self::DreamFailed => "dream_failed",
            Self::DreamRan => "dream_ran",
            Self::MemoryTool => "memory_tool",
            Self::MemoryEdited => "memory_edited",
            Self::MemoryImported => "memory_imported",
            Self::CodexSessionFiled => "codex_session_filed",
            Self::CodexSessionOpened => "codex_session_opened",
            Self::QueuedMessageRemoved => "queued_message_removed",
            Self::QueuedMessageRecalled => "queued_message_recalled",
            Self::TurnStopped => "turn_stopped",
            Self::StopForced => "stop_forced",
            Self::SessionStartStalled => "session_start_stalled",
            Self::TurnFinished => "turn_finished",
            Self::PartingPassCut => "parting_pass_cut",
            Self::AgentFellBack => "agent_fell_back",
            Self::ParkedSessionResetFailed => "parked_session_reset_failed",
            Self::FallbackMissed => "fallback_missed",
            Self::FallbackReasonMissing => "fallback_reason_missing",
            Self::ThreadFallbacksStale => "thread_fallbacks_stale",
            Self::ChatModelPicked => "chat_model_picked",
            Self::AgentReturned => "agent_returned",
            Self::FallbackFlapped => "fallback_flapped",
            Self::LimitResetEarly => "limit_reset_early",
            Self::ModelFellBack => "model_fell_back",
            Self::Resend => "resend",
            Self::NetworkWait => "network_wait",
            Self::AgentSwitchedByUser => "agent_switched_by_user",
            Self::HandoffCarried => "handoff_carried",
            Self::HandoffRecovery => "handoff_recovery",
            Self::AgentRetired => "agent_retired",
            Self::AgentIdleHeld => "agent_idle_held",
            Self::ProjectFolderWithheld => "project_folder_withheld",
            Self::OpencodeLoginsImported => "opencode_logins_imported",
            Self::LoginTyped => "login_typed",
            Self::ScreenPeerRefused => "screen_peer_refused",
            Self::ComputerCapability => "computer_capability",
            Self::ComputerUseTurnedOff => "computer_use_turned_off",
            Self::ComputerRefused => "computer_refused",
            Self::CodexSpeedListed => "codex_speed_listed",
            Self::BrowserSwitched => "browser_switched",
            Self::BrowserInstalled => "browser_installed",
            Self::BrowserStarted => "browser_started",
            Self::BrowserTabClosed => "browser_tab_closed",
            Self::BrowserClosed => "browser_closed",
            Self::BrowserRefused => "browser_refused",
            Self::BrowserPreferences => "browser_preferences",
            Self::BrowserShared => "browser_shared",
            Self::BrowserInspected => "browser_inspected",
            Self::BrowserWatched => "browser_watched",
            Self::BrowserTakenOver => "browser_taken_over",
            Self::BrowserHandedBack => "browser_handed_back",
            Self::BrowserUserAsked => "browser_user_asked",
            Self::BrowserDataDeleted => "browser_data_deleted",
            Self::AgentServerStarted => "agent_server_started",
            Self::MemoryNotice => "memory_notice",
            Self::WarmPatch => "warm_patch",
            Self::OwnFolderVersioned => "own_folder_versioned",
            Self::OwnFolderSaveFailed => "own_folder_save_failed",
            Self::ContextCompacted => "context_compacted",
            Self::Rebase => "rebase",
            Self::ContextCompactionFailed => "context_compaction_failed",
            Self::ContextRolledOver => "context_rolled_over",
            Self::CompactSizeRaised => "compact_size_raised",
            Self::UsageReadFailed => "usage_read_failed",
            Self::UsageReadSkipped => "usage_read_skipped",
            Self::ModelListFetched => "model_list_fetched",
            Self::AgentMcpRead => "agent_mcp_read",
            Self::SessionReset => "session_reset",
            Self::ClaudeChecklistUnreadable => "claude_checklist_unreadable",
            Self::ChatRewound => "chat_rewound",
            Self::PermissionAnswered => "permission_answered",
            Self::ApprovalCut => "approval_cut",
            Self::ApprovalUnmatched => "approval_unmatched",
            Self::ApprovalInScript => "approval_in_script",
            Self::DecisionAsked => "decision_asked",
            Self::DecisionAnswered => "decision_answered",
            Self::DecisionAnswerWaited => "decision_answer_waited",
            Self::DecisionReopened => "decision_reopened",
            Self::DecisionExpired => "decision_expired",
            Self::DecisionFailed => "decision_failed",
            Self::ElicitationReplied => "elicitation_replied",
            Self::ReactionAdded => "reaction_added",
            Self::HandoffAnswered => "handoff_answered",
            Self::RoutineSaved => "routine_saved",
            Self::RoutineToggled => "routine_toggled",
            Self::RoutineDeleted => "routine_deleted",
            Self::RoutineRun => "routine_run",
            Self::RoutineRetried => "routine_retried",
            Self::RoutineWebhookRefused => "routine_webhook_refused",
            Self::RoutineWaitingForSetup => "routine_waiting_for_setup",
            Self::RoutineReportFailed => "routine_report_failed",
            Self::RoutineScheduleUnreadable => "routine_schedule_unreadable",
            Self::RoutineSetupResumed => "routine_setup_resumed",
            Self::WorkflowBudget => "workflow_budget",
            Self::WorkflowWorktree => "workflow_worktree",
            Self::WorkflowReplayed => "workflow_replayed",
            Self::WorkflowStepRan => "workflow_step_ran",
            Self::WorkflowStepRetried => "workflow_step_retried",
            Self::WorkflowActivityOpened => "workflow_activity_opened",
            Self::WorkflowModelsChecked => "workflow_models_checked",
            Self::WorkflowLimitChanged => "workflow_limit_changed",
            Self::WorkflowScriptFailed => "workflow_script_failed",
            Self::NativeWorkflowSeen => "native_workflow_seen",
            Self::WorkflowComposition => "workflow_composition",
            Self::WorkflowSharedRun => "workflow_shared_run",
            Self::WorkflowFileReviewed => "workflow_file_reviewed",
            Self::WorkflowProjectReviewed => "workflow_project_reviewed",
            Self::WorkflowFileMoved => "workflow_file_moved",
            Self::WorkflowFileCreated => "workflow_file_created",
            Self::WorkflowScriptSubmitted => "workflow_script_submitted",
            Self::WorkflowScriptPreview => "workflow_script_preview",
            Self::WorkflowScriptSaveFailed => "workflow_script_save_failed",
            Self::WorkflowStepMismatched => "workflow_step_mismatched",
            Self::WorkflowRunEmpty => "workflow_run_empty",
            Self::ChainPaused => "chain_paused",
            Self::ChainContinued => "chain_continued",
            Self::BotMessageSent => "bot_message_sent",
            Self::BotMessageHeld => "bot_message_held",
            Self::QuestionEnded => "question_ended",
            Self::BotRequestStoppedStarting => "bot_request_stopped_starting",
            Self::ConversationRoundsLimited => "conversation_rounds_limited",
            Self::ConversationMessaged => "conversation_messaged",
            Self::SessionStarted => "session_started",
            Self::ConversationStarted => "conversation_started",
            Self::ConversationTurn => "conversation_turn",
            Self::ConclusionSubmitted => "conclusion_submitted",
            Self::ExchangeRecordFailed => "exchange_record_failed",
            Self::ThreadMessageUnnamed => "thread_message_unnamed",
            Self::RoundOpened => "round_opened",
            Self::RoundSettled => "round_settled",
            Self::RecordDelivered => "record_delivered",
            Self::ConclusionLost => "conclusion_lost",
            Self::MainChatHeld => "main_chat_held",
            Self::BotMessageQueueFull => "bot_message_queue_full",
            Self::BotMessageTurnLost => "bot_message_turn_lost",
            Self::RoutineProgressSaved => "routine_progress_saved",
            Self::FollowUpSet => "follow_up_set",
            Self::FollowUpFired => "follow_up_fired",
            Self::FollowUpCancelled => "follow_up_cancelled",
            Self::WorkAdded => "work_added",
            Self::WorkFinished => "work_finished",
            Self::WorkResumeFailed => "work_resume_failed",
            Self::ThreadToolRefused => "thread_tool_refused",
            Self::WorkSteered => "work_steered",
            Self::WorkStartedLate => "work_started_late",
            Self::WorkOverCeiling => "work_over_ceiling",
            Self::WorkWaitsForSeat => "work_waits_for_seat",
            Self::UsageGuard => "usage_guard",
            Self::WorktreesTidied => "worktrees_tidied",
            Self::BotProjectAdded => "bot_project_added",
            Self::BotProjectRemoved => "bot_project_removed",
            Self::BotProjectsMigrated => "bot_projects_migrated",
            Self::SharedMemoryUnstamped => "shared_memory_unstamped",
            Self::ProjectSettingsSet => "project_settings_set",
            Self::ProjectSettingsOffered => "project_settings_offered",
            Self::ProjectSettingsMigrated => "project_settings_migrated",
            Self::ProjectSettingsLinkFailed => "project_settings_link_failed",
            Self::LoginProfileSetupFailed => "login_profile_setup_failed",
            Self::ProjectMcpFailed => "project_mcp_failed",
            Self::ProjectHookFailed => "project_hook_failed",
            Self::ConnectorUnavailable => "connector_unavailable",
            Self::ConnectorSignInEnded => "connector_sign_in_ended",
            Self::ConnectorHealthChanged => "connector_health_changed",
            Self::WorkNeedsSignIn => "work_needs_sign_in",
            Self::SignInAskedBeforeFirst => "sign_in_asked_before_first",
            Self::StaleSignInCard => "stale_sign_in_card",
            Self::SignInOverruled => "sign_in_overruled",
            Self::SignInCheckSkipped => "sign_in_check_skipped",
            Self::SavedLoginSettled => "saved_login_settled",
            Self::FolderTrustAsked => "folder_trust_asked",
            Self::FolderTrustGranted => "folder_trust_granted",
            Self::FolderTrustDeclined => "folder_trust_declined",
            Self::ConnectionRequestExpired => "connection_request_expired",
            Self::ConnectionRequestFailed => "connection_request_failed",
            Self::ThreadSeen => "thread_seen",
            Self::ThreadAlertSkipped => "thread_alert_skipped",
            Self::AlertPushed => "alert_pushed",
            Self::AlertSkipped => "alert_skipped",
            Self::ChannelHandshakeFailed => "channel_handshake_failed",
            Self::PushTrimmed => "push_trimmed",
            Self::ChannelVersionRefused => "channel_version_refused",
            Self::CloudUpdateStalled => "cloud_update_stalled",
            Self::RelaySocketDropped => "relay_socket_dropped",
            Self::WindowFellBehind => "window_fell_behind",
            Self::ThreadPrChecked => "thread_pr_checked",
            Self::ThreadBackground => "thread_background",
            Self::ToolCardRepeated => "tool_card_repeated",
            Self::SubagentStepsClosed => "subagent_steps_closed",
            Self::ToolTitleFallback => "tool_title_fallback",
            Self::ThreadAgentTurn => "thread_agent_turn",
            Self::OwnTurnUnshown => "own_turn_unshown",
            Self::OwnTurnBeforeMessage => "own_turn_before_message",
            Self::OwnTurnAfterStop => "own_turn_after_stop",
            Self::StopBetweenRoundsLost => "stop_between_rounds_lost",
            Self::ThreadSettled => "thread_settled",
            Self::ThreadPhaseInvalid => "thread_phase_invalid",
            Self::MessageRouted => "message_routed",
            Self::WorkUpdated => "work_updated",
            Self::ThreadMessaged => "thread_messaged",
            Self::CrossDomainMessage => "cross_domain_message",
            Self::ThreadOverlapNoticed => "thread_overlap_noticed",
            Self::ThreadOverlapFailed => "thread_overlap_failed",
            Self::ThreadMessageMisrouted => "thread_message_misrouted",
            Self::WorktreeFillFailed => "worktree_fill_failed",
            Self::WorktreeRemoveFailed => "worktree_remove_failed",
            Self::WorktreeHeldByNested => "worktree_held_by_nested",
            Self::OrphanDevServersStopped => "orphan_dev_servers_stopped",
            Self::TaskWordsShown => "task_words_shown",
            Self::WorkRecalled => "work_recalled",
            Self::ThreadsDeleted => "threads_deleted",
            Self::OlderThreadsListed => "older_threads_listed",
            Self::McpClientCreated => "mcp_client_created",
            Self::AccessMigrated => "access_migrated",
            Self::AccessRulesChanged => "access_rules_changed",
            Self::McpClientRevoked => "mcp_client_revoked",
            Self::McpCall => "mcp_call",
            Self::McpThreadLaunched => "mcp_thread_launched",
            Self::McpTask => "mcp_task",
            Self::WorkMessaged => "work_messaged",
            Self::ThreadModelSwitched => "thread_model_switched",
            Self::ThreadOptionsSet => "thread_options_set",
            Self::ThreadRenamed => "thread_renamed",
            Self::WatchdogFlagged => "watchdog_flagged",
            Self::WatchdogLooked => "watchdog_looked",
            Self::GroupTurnLimited => "group_turn_limited",
            Self::GroupAnswered => "group_answered",
            Self::StrayMention => "stray_mention",
            Self::RoomWordsWithheld => "room_words_withheld",
            Self::BackgroundWaited => "background_waited",
            Self::JobFellBack => "job_fell_back",
            Self::DevServerStarted => "dev_server_started",
            Self::DevServerStopped => "dev_server_stopped",
            Self::DevServerAction => "dev_server_action",
            Self::DevServerDetected => "dev_server_detected",
            Self::VoiceCallStarted => "voice_call_started",
            Self::VoiceCallFinished => "voice_call_finished",
            Self::VoiceCallQuality => "voice_call_quality",
            Self::VoiceRequestFailed => "voice_request_failed",
            Self::VoiceModelLeftOut => "voice_model_left_out",
            Self::WindowRecovery => "window_recovery",
            Self::ChatWindowPageShort => "chat_window_page_short",
            Self::SshStepAfterDisconnect => "ssh_step_after_disconnect",
            Self::SshConnectProblem => "ssh_connect_problem",
            Self::SshKexGap => "ssh_kex_gap",
            Self::SetupTerminalFailed => "setup_terminal_failed",
            Self::ComputerHeadingTapped => "computer_heading_tapped",
            Self::RemoteScreenOpened => "remote_screen_opened",
            Self::RemoteScreenFinished => "remote_screen_finished",
            Self::ScreenTakenOver => "screen_taken_over",
            Self::ConnectorInstalled => "connector_installed",
            Self::ConnectorInstallFailed => "connector_install_failed",
            Self::AppConnectFailed => "app_connect_failed",
            Self::ConnectorsImported => "connectors_imported",
            Self::BotsImported => "bots_imported",
            Self::BotsExported => "bots_exported",
            Self::ConnectorRemoved => "connector_removed",
            Self::ConnectorUpdated => "connector_updated",
            Self::ConnectorSigninStarted => "connector_signin_started",
            Self::ConnectorDetailsOpened => "connector_details_opened",
            Self::SkillInstalled => "skill_installed",
            Self::SkillRemoved => "skill_removed",
            Self::SkillWritten => "skill_written",
            Self::TeamManaged => "team_managed",
            Self::ComputerLockWaited => "computer_lock_waited",
            Self::ArtifactPublished => "artifact_published",
            Self::VoiceNoteSent => "voice_note_sent",
            Self::FileShared => "file_shared",
            Self::VoiceNotePlayed => "voice_note_played",
            Self::DictationEnded => "dictation_ended",
            Self::CallPressIgnored => "call_press_ignored",
            Self::DictationSoundLate => "dictation_sound_late",
            Self::OnDeviceSpeech => "on_device_speech",
            Self::SpeechModelDownload => "speech_model_download",
            Self::FilePreviewOpened => "file_preview_opened",
            Self::BotQuoted => "bot_quoted",
            Self::BotSendWithdrawn => "bot_send_withdrawn",
            Self::ToolCallUnanswered => "tool_call_unanswered",
            Self::CredentialSaved => "credential_saved",
            Self::CredentialsReset => "credentials_reset",
            Self::AgentSetupStarted => "agent_setup_started",
            Self::AgentSetupFinished => "agent_setup_finished",
            Self::BotTerminalOpened => "bot_terminal_opened",
            Self::AgentSignedIn => "agent_signed_in",
            Self::LoginProfileChanged => "login_profile_changed",
            Self::SettingChanged => "setting_changed",
            Self::ReachAccountAnswered => "reach_account_answered",
            Self::ContinuedWithoutAccount => "continued_without_account",
            Self::JoinOfferAnswered => "join_offer_answered",
            Self::CloudKeySaved => "cloud_key_saved",
            Self::CloudComputerCreated => "cloud_computer_created",
            Self::CloudOfferOpened => "cloud_offer_opened",
            Self::CloudComputerRenamed => "cloud_computer_renamed",
            Self::CloudComputerDeleted => "cloud_computer_deleted",
            Self::CloudKeyRemoved => "cloud_key_removed",
            Self::CloudSnapshotsDeleted => "cloud_snapshots_deleted",
            Self::CloudComputerImported => "cloud_computer_imported",
            Self::CloudBotsMoved => "cloud_bots_moved",
            Self::KofiInviteShown => "kofi_invite_shown",
            Self::KofiInviteAnswered => "kofi_invite_answered",
            Self::MemoryBothOnAnswered => "memory_both_on_answered",
            Self::WhatsNewShown => "whats_new_shown",
            Self::SettingsUndoPreserved => "settings_undo_preserved",
            Self::IslandCompositionReset => "island_composition_reset",
            Self::IslandOldReplyLeftOut => "island_old_reply_left_out",
            Self::MessageCopied => "message_copied",
            Self::TextMenuUsed => "text_menu_used",
            Self::AgentBrowsed => "agent_browsed",
            Self::TerminalPasted => "terminal_pasted",
            Self::SpellingDictionaryDownload => "spelling_dictionary_download",
            Self::ArtifactBoxToggled => "artifact_box_toggled",
            Self::PanelSplit => "panel_split",
            Self::PanelMaximized => "panel_maximized",
            Self::PreviewOpened => "preview_opened",
            Self::PlanViewed => "plan_viewed",
            Self::PlanTabOpened => "plan_tab_opened",
            Self::RailMoreShown => "rail_more_shown",
            Self::RailMoreUsed => "rail_more_used",
            Self::ListLayoutChanged => "list_layout_changed",
            Self::ThreadsHeadingMark => "threads_heading_mark",
            Self::MarkdownMarkerShown => "markdown_marker_shown",
            Self::ApprovalOutcomeOverflow => "approval_outcome_overflow",
            Self::TextOverflow => "text_overflow",
            Self::BotDragRefused => "bot_drag_refused",
            Self::GroupPlaced => "group_placed",
            Self::HiddenSectionToggled => "hidden_section_toggled",
            Self::BotUnhidden => "bot_unhidden",
            Self::NotificationLevelSet => "notification_level_set",
            Self::DesktopNotificationOpened => "desktop_notification_opened",
            Self::NotificationsBlocked => "notifications_blocked",
            Self::RoutineRunsShown => "routine_runs_shown",
            Self::MenuBarIconShown => "menu_bar_icon_shown",
            Self::FallbackReordered => "fallback_reordered",
            Self::CloudKeeperChecked => "cloud_keeper_checked",
            Self::CloudSleepAsked => "cloud_sleep_asked",
            Self::JoinFromPhoneAnswered => "join_from_phone_answered",
            Self::DiscoveryFailed => "discovery_failed",
            Self::HostUpdateInstalled => "host_update_installed",
            Self::HostUpdateFinished => "host_update_finished",
            Self::AppUpdateFailed => "app_update_failed",
            Self::NetworkJoined => "network_joined",
            Self::NetworkChanged => "network_changed",
            Self::NetworkFailed => "network_failed",
            Self::NetworkLetterTakenBack => "network_letter_taken_back",
            Self::NetworkBotsUnknown => "network_bots_unknown",
            Self::NetworkConnectionsDropped => "network_connections_dropped",
            Self::RemoteCall => "remote_call",
            Self::RemoteCallServed => "remote_call_served",
            Self::RemoteGrantChanged => "remote_grant_changed",
            Self::RemoteGrantRefused => "remote_grant_refused",
            Self::GroupRemoteTurnServed => "group_remote_turn_served",
            Self::GroupRemoteMember => "group_remote_member",
            Self::GroupRemoteTurn => "group_remote_turn",
            Self::GroupRemoteRead => "group_remote_read",
            Self::GroupRemotePost => "group_remote_post",
            Self::RemoteSandboxChanged => "remote_sandbox_changed",
            Self::RemotePathMixed => "remote_path_mixed",
            Self::RemoteCopyHeld => "remote_copy_held",
            Self::RemoteFoldersDropped => "remote_folders_dropped",
            Self::BotComputerChanged => "bot_computer_changed",
            Self::RemoteFolderUsed => "remote_folder_used",
            Self::ApprovalsSyncFailed => "approvals_sync_failed",
            Self::ModeSwitchedInTurn => "mode_switched_in_turn",
            Self::ModeAppliedNow => "mode_applied_now",
            Self::TurnWentSilent => "turn_went_silent",
            Self::BotModelDropped => "bot_model_dropped",
            Self::QueuedMessageRestored => "queued_message_restored",
            Self::CardKept => "card_kept",
            Self::OwnActionApproval => "own_action_approval",
            Self::StoredAction => "stored_action",
            Self::NetworkSession => "network_session",
            Self::AssistantClient => "assistant_client",
            Self::AssistantTool => "assistant_tool",
            Self::NetworkSetup => "network_setup",
            Self::Exception => "$exception",
        }
    }
}
