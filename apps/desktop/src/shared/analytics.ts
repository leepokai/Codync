// App-level events the desktop app reports through the host's loopback `track`. The host accepts
// only the catalog's events and properties (docs/reference/analytics-events.md): feature use,
// never content.

import type { DeviceLevel } from './alerts'
import type { AlertAnalyticsKind } from './alerts'
import type { AccessPage } from './computer-access'
import type { PlanUnavailableReason } from './plans'
import type { SpeechEngine, SpeechFailure } from './speech'
import type { AppUpdateError, AppUpdateStage } from './update-failure'

/** Screens, sheets and tabs, named the same on every client. */
export type Screen =
  | 'chat'
  | 'bot_details'
  | 'bot_computer'
  | 'bot_browser'
  | 'own_browser'
  | 'browser_sessions'
  | 'side_chat'
  | 'memory'
  | 'routines'
  | 'marketplace'
  | 'settings'
  | 'computers'
  | 'usage'
  | 'account'
  | 'pairing'
  | 'voice_settings'
  | 'computer_access'
  | 'library'
  | 'artifact'
  | 'remote_screen'
  | 'thread'
  | 'thread_usage'
  | 'all_work'
  | 'workflows'
  | 'workflow'
  | 'workflowRun'
  | 'workflowEditor'

/** Which settled approval line: one request's own, or the folded line of several that ended alike. */
export type ApprovalRow = 'single' | 'grouped'

/** What a text ran out of: a title between the buttons of a bar, or a button. */
export type TextPart = 'title' | 'button' | 'error_card'

/** Outbound links, by what they lead to. */
export type Link = 'github' | 'docs' | 'issues' | 'discord' | 'app_store' | 'demo' | 'tailscale' | 'privacy' | 'support' | 'install_command' | 'whats_new_film' | 'pull_request' | 'markdown' | 'bare_url'

/** What was done in the full-size picture viewer. */
export type ImageAction = 'zoom' | 'copy_image' | 'copy_name' | 'download'
/** Where it was done: inside the full-size viewer, or from a picture's menu in a chat or the Library. */
export type ImageFrom = 'viewer' | 'menu'
/** Why a picture copy or download failed: its bytes weren't there, couldn't be converted, the clipboard refused them, or the transfer broke. */
export type ImageFailure = 'unavailable' | 'convert' | 'clipboard' | 'transfer'
/** What opened the message box over an artifact (its button, a draft left in it, the voice input shortcut) or folded it
 * away (the box's own button, Escape, a message sent). */
export type ArtifactBoxToggle = 'button' | 'draft' | 'voice_key' | 'escape' | 'sent'
/** A row of a text field's right-click menu: a spelling suggestion, Add to dictionary, or an editing command. */
export type TextMenuAction = 'suggestion' | 'learn' | 'cut' | 'copy' | 'paste' | 'select_all'
/** A page the window's rail keeps under More in a low window (`marketplace` is Extensions). */
export type MorePage = 'workflows' | 'browser' | 'network' | 'marketplace'
/** What keeps bots from sharing a new group, or it from being made. */
export type GroupBarrier = 'update' | 'apart' | 'account' | 'kept' | 'offline'
/** Whose terminal it is: an agent's install or sign-in, or the user's own shell. */
export type TerminalKind = 'setup' | 'shell'
/** How a paste into a terminal ended: typed into it, nothing on the clipboard, not taken by the computer, or its key pressed and no
 * paste came (#1634: Ctrl+V went to the program as a control character). */
export type TerminalPasteOutcome = 'done' | 'empty' | 'failed' | 'ignored'
/** Why an SSH computer isn't connected: it doesn't answer, ssh kept running but nothing came through its tunnel in time (#1538), a
 * computer that had codync-host no longer runs it, or it never had it. */
export type SSHProblem = 'unreachable' | 'tunnel_silent' | 'host_missing' | 'not_installed'
/** Why a sign-in names no post-quantum key exchange: this computer's ssh has none, or didn't say which it has. */
export type SSHKexGap = 'unsupported' | 'unanswered'
/** Where a connector's detail sheet opened: Extensions' catalog, or a chat's connection request. */
export type ConnectorFrom = 'extensions' | 'chat'
/** What a Connect tap did: showed where it runs and its keys, installed it, or started its sign-in. */
export type ConnectStep = 'setup' | 'install' | 'sign_in'
/** Which step of a Connect failed. */
export type ConnectFailure = 'install' | 'sign_in' | 'verify' | 'other'

export type SignInProvider = 'apple' | 'google' | 'github'
/** A secret the desktop app keeps at rest (`sealed-file`): the account session, or the cloud device key. */
export type SecretKind = 'session' | 'device_key'
/** Why a secret wasn't kept: the OS has no encryption for it here or held its key back in this run, or its saved copy couldn't be unsealed (deleted). */
export type SecretNotKept = 'no_encryption' | 'unreadable' | 'read_failed'

/** Only fixed categories, never a session, URL, error message or handler name. */
export type DesktopAuthIssue = 'callback_not_default' | 'restore_rejected' | 'restore_inactive' | 'restore_network' | 'restore_service' | 'restore_other'

/** Why a sign-in ended without an account. */
export type SignInFailure = 'cancelled' | 'timeout' | 'verification' | 'error'
/** What a sign-in that ended in `error` ran into, the same on every client (docs/reference/analytics-events.md). */
export type SignInCause = 'not_configured' | 'not_ready' | 'network' | 'refused' | 'provider' | 'other'
/** Why a sign-in ended without an account (`sign_in_failed`): `cause` only with `error`. */
export interface SignInEnd {
  reason: SignInFailure
  cause?: SignInCause
}

/** What carried a voice call: on-device speech, a realtime model, or cloud transcription and speech. */
export type VoiceCallEngine = 'on_device' | 'openai' | 'gemini' | 'cloud'
/** The first phase of a call's engine that lasted too long. */
export type VoiceStuck = 'none' | 'connecting' | 'reconnecting' | 'speaking'
/** What on-device speech was for. */
export type SpeechUse = 'dictation' | 'call'
/** How a dictation into a message box ended; `discarded`: its X. */
export type DictationOutcome = 'stopped' | 'sent' | 'discarded' | 'interrupted' | 'failed'
/** The button Call took the place of, in the composer. */
export type CallReplaced = 'interrupt' | 'stop' | 'send'
/** Why a call's engine gave up. */
export type VoiceFailure = 'none' | 'microphone' | 'connection' | 'provider'

/** What came of a window whose page crashed: it loaded again, or crashed too often and stays down. */
export type WindowRecoveryOutcome = 'reloaded' | 'gave_up'
/** What a crashed page was like when it went: which window, how long it had been up, its memory as last read (at most a
 *  minute before) and whether nobody was at the computer. */
export type CrashedPage = {
  window: 'chat' | 'island' | 'pairing' | 'other'
  /** Whole minutes since it loaded; absent for one that never did. */
  minutes_up?: number
  memory_mb?: number
  away: boolean
}
/** `silent`: nothing heard past the heartbeat's limit; `wake`: dropped when the computer woke from sleep, in case it was half-open. */
export type RelaySocketDrop = 'silent' | 'wake'
/** How the ask before Reach from anywhere turns on ended. */
export type ReachOutcome = 'added' | 'own_relay' | 'cancelled' | 'failed'
/** Why a computer couldn't be added to the account: the cloud couldn't be reached, it refused, or the host failed. */
export type ClaimFailure = 'unreachable' | 'refused' | 'host'

/** The HRESULTs Windows gives a toast its settings turned off (shared/error-report.ts). */
export type BlockedHresult = '0x803E0111' | '0x803E0114'

/** Why a setup terminal gave up (the phones send the same reasons, plus `input`). */
export type SetupTerminalFailure = 'start' | 'refused' | 'outdated_host' | 'reconnect' | 'gone'

export type AnalyticsEvent =
  | { event: 'app_opened'; at_login: boolean }
  | { event: 'window_opened' }
  /** The full Quit (`FullQuit`): confirmed (sent before the host stops), canceled, or its host wouldn't stop. */
  | { event: 'app_quit'; outcome: 'quit' | 'canceled' | 'stop_failed' }
  /** The host's start at login couldn't follow Open at login (`on`: what it was set to). */
  | { event: 'host_login_start_failed'; on: boolean }
  | { event: 'composer_pageup_scrolled_chat' }
  /** A draft came back without `files` of its files (0: none of the kept files could be read). */
  | { event: 'draft_files_restore_failed'; files: number }
  /** ⌘V attached files to a message box (`files`: how many); `text` only on a paste with text too, whether it reached the
   * field (`lost` is the dropped-text bug, always 0 since its fix), never the text. */
  | { event: 'composer_files_pasted'; from: 'field'; files: number; outcome: 'attached' | 'failed'; error?: 'unreadable' | 'too_large'; text?: 'kept' | 'lost' }
  | { event: 'onboarding_completed'; signed_in: boolean }
  | { event: 'computer_access_finished'; ready: boolean; onboarding: boolean }
  /** Setup reopened on a page saved before the app quit (it started over on its first page before 2.56.0). */
  | { event: 'computer_access_resumed'; page: AccessPage; advanced: boolean }
  | { event: 'sign_in_started'; provider: SignInProvider }
  | { event: 'sign_in_failed'; provider: SignInProvider; reason: SignInFailure; cause?: SignInCause }
  | { event: 'signed_in'; provider?: SignInProvider }
  | { event: 'signed_out' }
  | { event: 'desktop_auth_issue'; reason: DesktopAuthIssue }
  /** A secret wasn't kept at rest, once per run, kind and reason: the app signs in again after a restart. */
  | { event: 'secret_not_kept'; kind: SecretKind; reason: SecretNotKept }
  | { event: 'star_prompt_answered'; ask: 'first' | 'second'; starred: boolean }
  | { event: 'link_opened'; link: Link }
  /** No app opened a link (`openExternal` answered false): a reply's bare address, since its links became clickable. */
  | { event: 'link_open_failed'; link: Link }
  /** An agent's install or sign-in terminal gave up (`start`: no answer; `refused`; `outdated_host`; `reconnect`: 30 s of
   * failed reattaching while the computer was reachable; `gone`: the computer no longer has it). */
  | { event: 'setup_terminal_failed'; reason: SetupTerminalFailure }
  | { event: 'dev_server_action'; action: 'open' | 'copy' }
  | { event: 'voice_note_played'; outcome: 'played' }
  | { event: 'voice_note_played'; outcome: 'failed'; error: 'load' | 'playback' }
  | { event: 'screen_viewed'; screen: Screen }
  | { event: 'remote_screen_paused'; screen: 'bot_computer' | 'remote_screen' }
  | { event: 'image_preview_opened' }
  | { event: 'file_preview_opened'; kind: 'pdf' | 'text'; outcome: 'opened' }
  | { event: 'file_preview_opened'; kind: 'pdf' | 'text'; outcome: 'failed'; error: 'load' | 'content' }
  | { event: 'image_preview_action'; action: ImageAction; from: ImageFrom; outcome: 'done' | 'failed'; error?: ImageFailure }
  /** A connector's detail sheet opened; nothing connects until Connect. */
  | { event: 'connector_detail_opened'; from: ConnectorFrom; state: 'not_connected' | 'connected' | 'needs_sign_in' | 'needs_runtime' }
  | { event: 'connector_connect_tapped'; from: ConnectorFrom; step: ConnectStep }
  | { event: 'connector_connect_finished'; from: ConnectorFrom; outcome: 'connected' | 'cancelled' }
  | { event: 'connector_connect_finished'; from: ConnectorFrom; outcome: 'failed'; error: ConnectFailure }
  | { event: 'conversation_find_opened' }
  | { event: 'conversation_find_searched'; found: boolean }
  | { event: 'quote_opened'; found: boolean }
  /** The line answered requests fold to was opened; `count`: how many it stands for. */
  | { event: 'requests_opened'; count: number }
  /** A routine's line in the chat was opened; `count`: how many runs it stands for. */
  | { event: 'routine_notice_opened'; count: number }
  /** A manager's `Created bot …` line was clicked, which opens the new bot's chat. */
  | { event: 'created_bot_opened' }
  | { event: 'routine_runs_shown'; on: boolean }
  /** The Mac's menu bar icon was shown or hidden (Settings › General › System). */
  | { event: 'menu_bar_icon_shown'; on: boolean }
  /** A bot's fallbacks (or its threads') were put in another order in its settings form. */
  | { event: 'fallback_reordered'; via: 'drag' | 'keyboard' }
  /** A row of a bot's threads outside its seats was opened: a thread that takes none, or a group chat. */
  | { event: 'outside_thread_opened'; kind: 'thread' | 'reply' | 'question' }
  /** A conversation opened, from its capsule in a chat or the bot's list of what it does. `concluded`: that round had
   *  brought a conclusion or an outcome (which shows in place, with no conversation found). */
  | { event: 'conversation_opened'; from: 'row' | 'work'; found: boolean; concluded?: boolean }
  /** The line that stands for talks which brought nothing, the records a round began with, or the steps that led to an
   * answer was opened. */
  | { event: 'conversation_unfolded'; what: 'talks' | 'records' | 'steps'; count: number }
  | { event: 'panel_tabs_dragged'; action: 'reorder' | 'pan'; outcome: 'changed' | 'unchanged' | 'cancelled' }
  | { event: 'group_task_opened'; found: boolean }
  /** A chat's `Planning · …` notice was clicked: whether its plan thread opened in the panel beside the chat (not once it is gone). */
  | { event: 'plan_notice_opened'; panel: boolean }
  | { event: 'needs_you_opened'; target: 'thread' | 'card' | 'no_card' }
  | { event: 'voice_call_started'; engine: VoiceCallEngine }
  | { event: 'voice_call_quality'; engine: VoiceCallEngine; ready_ms?: number; reconnects: number; stuck: VoiceStuck; failure: VoiceFailure
      /** Gemini's Google Search was on; `searches`: answers with its suggestions (never the query). */
      google_search?: true; searches?: number }
  /** A dictation a message box showed is over: `during` is its last phase. `interrupted`: another chat, a call, the box went away. */
  | { event: 'dictation_ended'; outcome: DictationOutcome; during: 'downloading' | 'listening' | 'transcribing'; engine: 'on_device' | 'openai' | 'gemini' }
  /** A press on the composer's Call button that began before Call was there, or just after it took `replaced`'s place: no call. */
  | { event: 'call_press_ignored'; replaced: CallReplaced }
  /** Dictation with a provider: the open microphone's first sound came late (`SOUND_LATE_MS`). `pill_shown`: the bar already
   * ran, so what was said meanwhile was lost (before 2.64.0 always); false, the bar waited for the sound. */
  | { event: 'dictation_sound_late'; delay_ms: number; pill_shown: boolean }
  /** On-device speech ended, or couldn't start (macOS); `engine` is left out when it didn't get that far. `last_words_missing`: the
   * recognizer never gave the last words of something said in it. */
  | { event: 'on_device_speech'; use: SpeechUse; engine?: SpeechEngine; last_words_missing?: true; outcome: 'done' }
  | { event: 'on_device_speech'; use: SpeechUse; engine?: SpeechEngine; last_words_missing?: true; outcome: 'failed'; error: SpeechFailure }
  /** A language's speech model was downloaded, for the first dictation or call in that language (macOS); `cancelled`: nobody waited for it. */
  | { event: 'speech_model_download'; engine: SpeechEngine; outcome: 'installed' | 'cancelled'; seconds: number }
  | { event: 'speech_model_download'; engine: SpeechEngine; outcome: 'failed'; error: SpeechFailure; seconds: number }
  | ({ event: 'window_recovery'; outcome: WindowRecoveryOutcome } & CrashedPage)
  /** The chat window sat at its minimum with its page below the floor (the composer cut off, #476, #1268): its minimum was
   * measured again. Once per run. */
  | { event: 'chat_window_page_short' }
  /** A disconnected SSH computer's connection attempt reached a step it no longer shows. */
  | { event: 'ssh_step_after_disconnect' }
  /** Reconnect on an offline computer's heading in the bot list (iOS and Android send `fold` and the others too). */
  | { event: 'computer_heading_tapped'; target: 'reconnect' }
  | { event: 'memory_both_on_answered'; confirmed: boolean }
  /** An SSH computer stopped connecting, once per change of why: so a computer that's away is never counted as one without its host. */
  | { event: 'ssh_connect_problem'; problem: SSHProblem }
  /** The app's own update failed: where (`stage`), what it ran into (a category), and whether the person had started it. */
  | { event: 'app_update_failed'; stage: AppUpdateStage; error: AppUpdateError; manual: boolean }
  /** A sign-in left the key exchange to this computer's ssh, with no post-quantum one put first. Once per run and reason. */
  | { event: 'ssh_kex_gap'; reason: SSHKexGap }
  | { event: 'reach_account_answered'; outcome: ReachOutcome; error?: ClaimFailure }
  | { event: 'continued_without_account' }
  | { event: 'join_offer_answered'; outcome: 'added' | 'kept_out' | 'failed' }
  | { event: 'cloud_key_saved'; outcome: 'saved' | 'refused' | 'failed'; provider: string }
  | { event: 'cloud_computer_created'; outcome: 'created' | 'refused' | 'failed'; provider: string }
  | { event: 'cloud_computer_imported'; outcome: 'imported' | 'refused' | 'failed'; provider: string }
  | { event: 'cloud_offer_opened'; provider: string }
  | { event: 'cloud_computer_renamed'; outcome: 'renamed' | 'failed' }
  | { event: 'cloud_computer_deleted'; outcome: 'deleted' | 'refused' | 'failed'; provider: string }
  | { event: 'cloud_snapshots_deleted'; outcome: 'deleted' | 'refused' | 'failed'; provider: string }
  | { event: 'cloud_key_removed'; outcome: 'removed' | 'refused' | 'failed'; provider: string }
  | { event: 'kofi_invite_shown'; ask: number }
  | { event: 'kofi_invite_answered'; ask: number; opened: boolean }
  | { event: 'whats_new_shown' }
  | { event: 'settings_undo_preserved' }
  /** An IME composition in the notch's message field started over before it ended: a late re-render broke it (#761). */
  | { event: 'island_composition_reset' }
  /** A bot's turn ended without a message of its own, and the notch's card left out the chat's older one (#588). */
  | { event: 'island_old_reply_left_out' }
  /** A message's right-click (or hover) Copy: the text selected in it, or the whole message (#758: it ignored the selection). */
  | { event: 'message_copied'; part: 'selection' | 'whole' }
  /** A row of a text field's right-click menu was picked: which, never the text. `failed`: the field was gone, or the
   * dictionary refused the word. */
  | { event: 'text_menu_used'; action: TextMenuAction; outcome: 'done' | 'failed' }
  /** Another agent's or login's models were looked at in a conversation's model panel: one was picked, or the panel closed
   * without a change (#1605: looking alone used to switch). */
  | { event: 'agent_browsed'; outcome: 'picked' | 'left' }
  /** A paste into an agent's setup terminal or the user's shell, never its text. */
  | { event: 'terminal_pasted'; terminal: TerminalKind; outcome: TerminalPasteOutcome }
  /** Linux: the spelling dictionary's download failed (its first failure), or worked on a later try. */
  | { event: 'spelling_dictionary_download'; outcome: 'failed' | 'recovered' }
  /** The message box over an artifact opened out of its button, or folded back into it: what did that, and whether it held
   * an unsent message then, never its words. */
  | { event: 'artifact_box_toggled'; open: boolean; by: ArtifactBoxToggle; draft: boolean }
  | { event: 'panel_split'; on: boolean }
  /** A plan thread's plan shown in its panel tab: the version shown. */
  | { event: 'plan_viewed'; version: number }
  /** A plan thread's `v<n>` button or `Plan saved` row, in that thread's tab of a bot's panel: its plan opened as a tab
   * beside it, or `no_tab` when the panel had no tab for it (it showed the empty chooser before 2.59.0). */
  | { event: 'plan_tab_opened'; outcome: 'shown' | 'no_tab' }
  | { event: 'panel_maximized'; on: boolean }
  | { event: 'preview_opened'; from: 'address' | 'dev_server' | 'link' }
  /** In a low window More took the place of four of the rail's pages, once per app session and outcome:
   * the rest `fits`, or the rail is cut off all the same (the bug before 2.67.1, which stays at 0). */
  | { event: 'rail_more_shown'; fits: boolean }
  /** A page was opened from the rail's More. */
  | { event: 'rail_more_used'; page: MorePage }
  | { event: 'list_layout_changed'; list: 'bots' | 'threads'; option: 'folder' | 'bot' | 'computer' | 'status' | 'activity'; on: boolean }
  /** A folded Threads heading showed a coral mark, once per app session: whose thread gave it, and whether bot
   * threads' status shows on its computer (`bot` with it off is the folded-heading bug, always 0 since its fix). */
  | { event: 'threads_heading_mark'; source: 'user' | 'bot'; bot_status: boolean }
  | { event: 'markdown_marker_shown' }
  /** A settled approval line's outcome ran past the line (`row`: one request's or a folded run's), once per app session. */
  | { event: 'approval_outcome_overflow'; row: ApprovalRow }
  /** A text ran past the button or title it stands on, once per app session and part. */
  | { event: 'text_overflow'; part: TextPart }
  /** A dragged bot was dropped on another computer's row it can't join; `grouped: false` is the merged-list bug, always 0 since its fix. */
  | { event: 'bot_drag_refused'; grouped: boolean }
  /** What came of choosing a new group chat's computer, where there are several (`computers`): it was made there or couldn't
   * be (`chosen`: the user picked the computer, not the form), or something stood in the way, once per reason and form. */
  | { event: 'group_placed'; outcome: 'made' | 'failed'; chosen: boolean; computers: number }
  | { event: 'group_placed'; outcome: 'blocked'; why: GroupBarrier; computers: number }
  /** The Bots list's Hidden section was unfolded (`open`) or folded. */
  | { event: 'hidden_section_toggled'; open: boolean }
  /** A hidden bot was shown again from its row's menu in the Hidden section. */
  | { event: 'bot_unhidden'; source: 'list' }
  | { event: 'notification_level_set'; level: DeviceLevel }
  /** The message box took a picked skill's chip out: where it stood, never which skill. */
  | { event: 'skill_chip_removed'; place: 'start' | 'text' }
  /** The `/` list's Plan was picked where the bot has no plan mode here (`planUnavailable`): why, never the text. */
  | { event: 'plan_unavailable'; reason: PlanUnavailableReason; at: 'menu' | 'command' }
  /** A sent message starting with a `/command` found no bot to read its commands from, so its bubble drew them as text. */
  | { event: 'command_bubble_unresolved'; where: 'chat' | 'thread' }
  | { event: 'desktop_notification_opened'; kind: AlertAnalyticsKind }
  /** Windows settings blocked a toast (`0x803E0111` or `0x803E0114`), once per run and HRESULT: Settings says notifications are off. */
  | { event: 'notifications_blocked'; hresult: BlockedHresult }
  /** A computer turned the encrypted channel's handshake down for a version (remote-relay.md §6.2): which side must update. */
  | { event: 'channel_version_refused'; needs: 'host' | 'app' }
  /** The channel to a cloud computer gave up on its relay socket (#1459). */
  | { event: 'relay_socket_dropped'; cause: RelaySocketDrop }
  /** A Codync Cloud computer stayed behind this app's `minHost` for the whole wait for its update (#802), once per wait. */
  | { event: 'cloud_update_stalled' }
  /** A bot's change waited over 5 s for the window to take it in (once per run): the window can't keep up, or hung. */
  | { event: 'window_fell_behind'; seconds: number; catch_up: boolean }

/** `track`'s body: the event with its properties, from the desktop app. */
export const trackBody = (event: AnalyticsEvent) => ({ ...event, app: 'desktop' as const })

/**
 * Whether the app may send `host_setup_failed` itself (`host` is the owner's analytics setting as
 * its host last answered it): when it's on, or still unknown on a computer whose host never stored
 * one, so an owner who turned analytics off is never reported.
 */
export const maySendSetupFailure = (host: unknown, hostHasData: boolean) => host === true || (host === undefined && !hostHasData)
