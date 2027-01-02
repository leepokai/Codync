package com.codync.android

import android.content.Context
import android.os.Build
import com.codync.android.core.CloudError
import com.codync.android.core.FilePreview
import com.codync.android.core.HostError
import com.codync.android.core.NotificationLevel
import com.codync.android.core.PairingProblem
import com.codync.android.core.ThreadOrigin
import com.codync.android.core.VersionMismatch
import com.codync.android.core.VersionRefusal
import com.codync.android.core.VoiceProvider
import com.codync.android.design.KeyboardGesture
import com.codync.android.design.LightGlassReason
import com.google.android.play.core.review.ReviewException
import com.google.android.play.core.review.model.ReviewErrorCode
import java.io.IOException
import java.io.InterruptedIOException
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonPrimitive

/**
 * What the phone reports (iOS `AnalyticsEvent`; every event and value: docs/reference/analytics-events.md).
 * Properties are typed: counts, booleans and the catalog's values, never content. Bot and message events
 * come from the computer's host instead.
 */
internal sealed class AnalyticsEvent(val name: String) {
    open val properties: Map<String, JsonElement> get() = emptyMap()

    /** `widgets` is null when the launcher can't say how many are installed. */
    data class AppOpened(val notifications: NotificationAccess, val widgets: Int?) : AnalyticsEvent("app_opened") {
        override val properties get() = mapOf("notifications" to notifications.json) + listOfNotNull(widgets?.let { "widgets" to JsonPrimitive(it) })

        companion object {
            fun of(context: Context) = AppOpened(NotificationAccess.of(context), runCatching { CodyncWidgets.installed(context) }.getOrNull())
        }
    }
    data object WidgetUpdatesCoalesced : AnalyticsEvent("widget_updates_coalesced")

    data class OnboardingStepViewed(val step: OnboardingStep) : AnalyticsEvent("onboarding_step_viewed") {
        override val properties get() = mapOf("step" to step.json)
    }
    data class OnboardingCompleted(val via: OnboardingVia) : AnalyticsEvent("onboarding_completed") {
        override val properties get() = mapOf("via" to via.json)
    }
    data class SignInStarted(val provider: SignInProvider) : AnalyticsEvent("sign_in_started") {
        override val properties get() = mapOf("provider" to provider.json)
    }
    /** [cause] only with [SignInFailure.Error]. */
    data class SignInFailed(val provider: SignInProvider, val reason: SignInFailure, val cause: SignInCause? = null) : AnalyticsEvent("sign_in_failed") {
        override val properties get() = mapOf("provider" to provider.json, "reason" to reason.json) + listOfNotNull(cause?.let { "cause" to it.json })
    }
    data class SignedIn(val provider: SignInProvider) : AnalyticsEvent("signed_in") {
        override val properties get() = mapOf("provider" to provider.json)
    }
    data object SwitchNoticeTruncated : AnalyticsEvent("switch_notice_truncated")
    data object SignedOut : AnalyticsEvent("signed_out")
    /** The app's Conscrypt didn't load at launch ([error]: the exception's type), so its TLS isn't post-quantum. */
    data class PostQuantumTlsUnavailable(val error: String) : AnalyticsEvent("pq_tls_unavailable") {
        override val properties get() = mapOf("error" to JsonPrimitive(error))
    }
    data object ContinuedWithoutAccount : AnalyticsEvent("continued_without_account")
    /** Loading the chats ran out of memory: [chats] loaded deeply, [paged] whether one was paged back. */
    data class ChatOutOfMemory(val chats: Int, val paged: Boolean) : AnalyticsEvent("chat_out_of_memory") {
        override val properties get() = mapOf("chats" to JsonPrimitive(chats), "paged" to JsonPrimitive(paged))
    }
    data object ComputerFoundOnNetwork : AnalyticsEvent("computer_found_on_network")
    /**
     * The phone's copy of a computer started over ([cause]) on connecting or in the middle of the event stream ([during]).
     * Until 2.65.0 one in the stream left the Bots list empty until the app reconnected (#1391).
     */
    data class MirrorStartedOver(val cause: MirrorReset, val during: MirrorResetMoment) : AnalyticsEvent("mirror_started_over") {
        override val properties get() = mapOf("cause" to cause.json, "during" to during.json)
    }
    /**
     * A roster read the fixed 20 s limit before 2.65.0 failed (#967): one that [RosterReadOutcome.Finished] after
     * [seconds] anyway, or one the computer [RosterReadOutcome.Stalled] on.
     */
    data class RosterReadSlow(val outcome: RosterReadOutcome, val seconds: Long) : AnalyticsEvent("roster_read_slow") {
        override val properties get() = mapOf("outcome" to outcome.json, "seconds" to JsonPrimitive(seconds))

        companion object {
            /** The event for a roster read that took [elapsedMs] and ended in [error] (null: it finished), if it's one. */
            fun of(error: Throwable?, elapsedMs: Long): RosterReadSlow? = when {
                error is IOException && error.cause is TimeoutCancellationException -> RosterReadSlow(RosterReadOutcome.Stalled, elapsedMs / 1_000)
                error == null && elapsedMs >= 20_000 -> RosterReadSlow(RosterReadOutcome.Finished, elapsedMs / 1_000)
                else -> null
            }
        }
    }
    /** A computer turned this app's channel version away (iOS `channelVersionRefused`): which side has to update. */
    data class ChannelVersionRefused(val needs: UpdateSide) : AnalyticsEvent("channel_version_refused") {
        override val properties get() = mapOf("needs" to needs.json)

        companion object {
            fun of(refusal: VersionRefusal) = ChannelVersionRefused(
                if (refusal.mismatch(BuildConfig.VERSION_NAME) is VersionMismatch.UpdateHost) UpdateSide.Host else UpdateSide.App)
        }
    }
    /** A Codync Cloud computer stayed behind this app's `minHost` for the whole wait for its update (#802), once per wait. */
    data object CloudUpdateStalled : AnalyticsEvent("cloud_update_stalled")
    data object AddToAccountAsked : AnalyticsEvent("add_to_account_asked")
    data object AddToAccountCompleted : AnalyticsEvent("add_to_account_completed")
    data class AddToAccountFailed(val reason: AddToAccountFailure) : AnalyticsEvent("add_to_account_failed") {
        override val properties get() = mapOf("reason" to reason.json)
    }
    /** The user gave Codync Cloud the key to their own account with a cloud provider ([provider]: the cloud's id for it,
     * such as `boat`; iOS `cloudKeySaved`); never the key or its hint. */
    data class CloudKeySaved(val outcome: CloudKeyOutcome, val provider: String) : AnalyticsEvent("cloud_key_saved") {
        override val properties get() = mapOf("outcome" to outcome.json, "provider" to JsonPrimitive(provider))
    }
    /** The user opened a provider's free plan from its key sheet ([provider]: the cloud's id for it; iOS `cloudOfferOpened`). */
    data class CloudOfferOpened(val provider: String) : AnalyticsEvent("cloud_offer_opened") {
        override val properties get() = mapOf("provider" to JsonPrimitive(provider))
    }
    /** The user made a Codync Cloud computer on a provider ([provider]: the cloud's id for it; iOS `cloudComputerCreated`). */
    data class CloudComputerCreated(val outcome: CloudCreateOutcome, val provider: String) : AnalyticsEvent("cloud_computer_created") {
        override val properties get() = mapOf("outcome" to outcome.json, "provider" to JsonPrimitive(provider))
    }
    /** The user added a machine already in their [provider] account as a Codync Cloud computer (iOS `cloudComputerImported`). */
    data class CloudComputerImported(val outcome: CloudImportOutcome, val provider: String) : AnalyticsEvent("cloud_computer_imported") {
        override val properties get() = mapOf("outcome" to outcome.json, "provider" to JsonPrimitive(provider))
    }
    /** The user renamed one of their Codync Cloud computers; never the name (iOS `cloudComputerRenamed`). */
    data class CloudComputerRenamed(val outcome: CloudRenameOutcome) : AnalyticsEvent("cloud_computer_renamed") {
        override val properties get() = mapOf("outcome" to outcome.json)
    }
    /** The user deleted one of their Codync Cloud computers ([provider]: the cloud's id for the one it ran on; iOS `cloudComputerDeleted`). */
    data class CloudComputerDeleted(val outcome: CloudDeleteOutcome, val provider: String) : AnalyticsEvent("cloud_computer_deleted") {
        override val properties get() = mapOf("outcome" to outcome.json, "provider" to JsonPrimitive(provider))
    }
    /** The user deleted a Codync Cloud computer's snapshots ([provider]: the cloud's id for the one it runs on; iOS `cloudSnapshotsDeleted`). */
    data class CloudSnapshotsDeleted(val outcome: CloudDeleteOutcome, val provider: String) : AnalyticsEvent("cloud_snapshots_deleted") {
        override val properties get() = mapOf("outcome" to outcome.json, "provider" to JsonPrimitive(provider))
    }
    /** The user removed the key to their own account with [provider] (the cloud's id for it; iOS `cloudKeyRemoved`). */
    data class CloudKeyRemoved(val outcome: CloudRemoveOutcome, val provider: String) : AnalyticsEvent("cloud_key_removed") {
        override val properties get() = mapOf("outcome" to outcome.json, "provider" to JsonPrimitive(provider))
    }
    /** Signing in took the signed-out pairings ([MovedKeys]). */
    data class SignedOutPairingsMoved(val computers: Int, val keys: MovedKeys) : AnalyticsEvent("signed_out_pairings_moved") {
        override val properties get() = mapOf("computers" to JsonPrimitive(computers), "keys" to keys.json)
    }
    /** A tap on an agent setup terminal's sign-in keys (iOS `setupTerminalUsed`): [action] `copy_link` or `paste`. */
    data class SetupTerminalUsed(val action: String) : AnalyticsEvent("setup_terminal_used") {
        override val properties get() = mapOf("action" to JsonPrimitive(action))
    }
    /** An agent setup terminal gave up (iOS `setupTerminalFailed`). */
    data class SetupTerminalFailed(val reason: com.codync.android.core.SetupTerminalFailure) : AnalyticsEvent("setup_terminal_failed") {
        override val properties get() = mapOf("reason" to JsonPrimitive(reason.wire))
    }
    /** [cause] only with [PairingFailure.Other]. */
    data class PairingFailed(val reason: PairingFailure, val cause: PairingCause? = null) : AnalyticsEvent("pairing_failed") {
        override val properties get() = mapOf("reason" to reason.json) + listOfNotNull(cause?.let { "cause" to it.json })

        companion object {
            fun of(error: Throwable): PairingFailed {
                val reason = PairingFailure.of(error)
                return PairingFailed(reason, if (reason == PairingFailure.Other) PairingCause.of(error) else null)
            }
        }
    }
    /** Sends the computer's analytics key (`Analytics.computerTag`), never its id. */
    data class ComputerPaired(val via: PairedVia, val computerId: String) : AnalyticsEvent("computer_paired") {
        override val properties get() = mapOf("via" to via.json, "computer" to JsonPrimitive(Analytics.computerTag(computerId)))
    }
    /** The question a pairing link opened from outside the app asks first (iOS `pairingLinkAnswered`). */
    data class PairingLinkAnswered(val answer: PairingLinkAnswer) : AnalyticsEvent("pairing_link_answered") {
        override val properties get() = mapOf("answer" to answer.json)
    }
    data object AccessRequested : AnalyticsEvent("access_requested")
    data class AccessRequestFailed(val reason: AccessFailure) : AnalyticsEvent("access_request_failed") {
        override val properties get() = mapOf("reason" to reason.json)
    }
    data class NotificationsAnswered(val granted: Boolean, val source: PromptSource) : AnalyticsEvent("notifications_answered") {
        override val properties get() = mapOf("granted" to JsonPrimitive(granted), "source" to source.json)
    }
    data class NotificationOpened(val kind: NotificationKind) : AnalyticsEvent("notification_opened") {
        override val properties get() = mapOf("kind" to kind.json)
    }
    /** How much a computer notifies this phone was picked in its card's menu (iOS `notificationLevelSet`). */
    data class NotificationLevelSet(val level: NotificationLevel) : AnalyticsEvent("notification_level_set") {
        override val properties get() = mapOf("level" to JsonPrimitive(level.wire))
    }
    data class SettingChanged(val setting: PhoneSetting, val on: Boolean) : AnalyticsEvent("setting_changed") {
        override val properties get() = mapOf("setting" to setting.json, "on" to JsonPrimitive(on))
    }
    /** The cooldown is used up and Google Play is about to be asked; not that its window showed (iOS `reviewRequested`). */
    data class ReviewRequested(val prompts: Int) : AnalyticsEvent("review_requested") {
        override val properties get() = mapOf("prompts" to JsonPrimitive(prompts), "policy" to JsonPrimitive("v2"))
    }
    /** Google Play couldn't be asked for its review window (Android only: StoreKit reports nothing). */
    data class ReviewRequestFailed(val error: ReviewFailure) : AnalyticsEvent("review_request_failed") {
        override val properties get() = mapOf("error" to error.json)
    }
    /** Rate on Google Play, in Settings (iOS `reviewLinkOpened`). */
    data object ReviewLinkOpened : AnalyticsEvent("review_link_opened") {
        override val properties get() = mapOf("source" to JsonPrimitive("settings"))
    }
    /** Another agent's or login's models were looked at in a conversation's model panel (#1605: looking alone used to switch). */
    data class AgentBrowsed(val outcome: AgentBrowse) : AnalyticsEvent("agent_browsed") {
        override val properties get() = mapOf("outcome" to outcome.json)
    }
    /** The What's new window is on screen after an update (iOS `whatsNewShown`). */
    data object WhatsNewShown : AnalyticsEvent("whats_new_shown")
    data object SettingsUndoPreserved : AnalyticsEvent("settings_undo_preserved")
    data class LinkOpened(val link: OutboundLink) : AnalyticsEvent("link_opened") {
        override val properties get() = mapOf("link" to link.json)
    }
    /** No app on the phone opened a link (no browser or mail app). */
    data class LinkOpenFailed(val link: OutboundLink) : AnalyticsEvent("link_open_failed") {
        override val properties get() = mapOf("link" to link.json)
    }
    data class VoiceCallStarted(val engine: VoiceEngineKind) : AnalyticsEvent("voice_call_started") {
        override val properties get() = mapOf("engine" to engine.json)
    }
    /** A call went on while another page than its bot's chat was in front, once per call. */
    data object VoiceCallLeftChat : AnalyticsEvent("voice_call_left_chat")
    /** How one engine of a call fared ([com.codync.android.core.CallQuality]). */
    data class VoiceCallQuality(val engine: VoiceEngineKind, val report: com.codync.android.core.CallQuality.Report) : AnalyticsEvent("voice_call_quality") {
        override val properties get() = mapOf("engine" to engine.json, "reconnects" to JsonPrimitive(report.reconnects),
            "stuck" to JsonPrimitive(report.stuck.wire), "failure" to JsonPrimitive(report.failure?.wire ?: "none")) +
            listOfNotNull(report.readyMs?.let { "ready_ms" to JsonPrimitive(it) }) +
            // Google Search: whether it was on and how many answers used it, never the query.
            (report.searches?.let { mapOf("google_search" to JsonPrimitive(true), "searches" to JsonPrimitive(it)) } ?: emptyMap())
    }
    data class ScreenViewed(val screen: AnalyticsScreen) : AnalyticsEvent("screen_viewed") {
        override val properties get() = mapOf("screen" to screen.json)
    }
    /** A computer's screen stopped streaming after a while with nobody touching the app: the bot details' picture
     * ([AnalyticsScreen.BotComputer]) or the full viewer ([AnalyticsScreen.RemoteScreen]). */
    data class RemoteScreenPaused(val screen: AnalyticsScreen) : AnalyticsEvent("remote_screen_paused") {
        override val properties get() = mapOf("screen" to screen.json)
    }
    /** A picture in a chat or the Library opened full size. Never the picture or its name. */
    data object ImagePreviewOpened : AnalyticsEvent("image_preview_opened")
    /** A shared PDF or text file shown in the app (once per opening), or why it couldn't be: its download (`load`) or
     *  what's in it (`content`). Never the file or its name. */
    data class FilePreviewOpened(val kind: FilePreview, val error: PreviewError? = null) : AnalyticsEvent("file_preview_opened") {
        override val properties get() = mapOf("kind" to JsonPrimitive(kind.wire),
            "outcome" to JsonPrimitive(if (error == null) "opened" else "failed")) + listOfNotNull(error?.let { "error" to it.json })
    }
    /**
     * Something done to a picture (at most one `zoom` per opening), where from, and how it went: `error` is set only when it
     * failed. Never the picture or its name.
     */
    data class ImagePreviewAction(val action: ImageAction, val from: ImageFrom, val error: ImageError? = null) : AnalyticsEvent("image_preview_action") {
        override val properties get() = mapOf("action" to action.json, "from" to from.json,
            "outcome" to JsonPrimitive(if (error == null) "done" else "failed")) + listOfNotNull(error?.let { "error" to it.json })
    }
    /** A file a bot shared in a chat saved to the phone's Downloads, or handed to the share sheet ([to]), once its download
     *  ends (a cancel reports nothing); never its name or content. */
    data class ChatFileSaved(val to: FileDestination, val error: FileSaveError? = null) : AnalyticsEvent("chat_file_saved") {
        override val properties get() = mapOf("to" to JsonPrimitive(when (to) { FileDestination.Downloads -> "downloads"; FileDestination.Share -> "share" }),
            "outcome" to JsonPrimitive(if (error == null) "done" else "failed")) + listOfNotNull(error?.let { "error" to it.json })
    }
    /** A connector's detail sheet opened, and what it showed then; nothing connects until Connect. */
    data class ConnectorDetailOpened(val from: ConnectorFrom, val state: ConnectorState) : AnalyticsEvent("connector_detail_opened") {
        override val properties get() = mapOf("from" to from.json, "state" to state.json)
    }
    /** A connector's sign-in was to open its page, and nothing opened (#1900). */
    data class ConnectorSignInUnopened(val reason: SignInUnopened) : AnalyticsEvent("connector_sign_in_unopened") {
        override val properties get() = mapOf("reason" to reason.json)
    }
    /** Connect tapped on a connector's detail sheet: [step] says what the tap did. */
    data class ConnectorConnectTapped(val from: ConnectorFrom, val step: ConnectStep) : AnalyticsEvent("connector_connect_tapped") {
        override val properties get() = mapOf("from" to from.json, "step" to step.json)
    }
    /** How a Connect ended; `error` (which step failed) only when it failed. */
    data class ConnectorConnectFinished(val from: ConnectorFrom, val outcome: ConnectOutcome) : AnalyticsEvent("connector_connect_finished") {
        override val properties get() = mapOf("from" to from.json, "outcome" to outcome.json) +
            listOfNotNull((outcome as? ConnectOutcome.Failed)?.let { "error" to it.step.json })
    }
    /** A dev server opened, or its address copied; the host reports what it does itself. */
    data class DevServerAction(val use: DevServerUse) : AnalyticsEvent("dev_server_action") {
        override val properties get() = mapOf("action" to use.json)
    }
    /** A voice note started from its beginning, or which step broke ([failure]); never which note. */
    data class VoiceNotePlayed(val failure: VoiceNoteFailure?) : AnalyticsEvent("voice_note_played") {
        override val properties get() =
            mapOf("outcome" to JsonPrimitive(if (failure == null) "played" else "failed")) + listOfNotNull(failure?.let { "error" to it.json })
    }
    /** A dictation the message box showed is over: how, in which phase, and who transcribed it, null on device (iOS `dictationEnded`). */
    data class DictationEnded(val outcome: DictationOutcome, val during: DictationPhase, val provider: VoiceProvider?) : AnalyticsEvent("dictation_ended") {
        override val properties get() = mapOf("outcome" to outcome.json, "during" to during.json, "engine" to JsonPrimitive(provider?.id ?: "on_device"))
    }
    /**
     * A press on the message box's Call button that began before Call was there, or just after it took [replaced]'s place: it
     * started no call (iOS `callPressIgnored`).
     */
    data class CallPressIgnored(val replaced: CallReplaced) : AnalyticsEvent("call_press_ignored") {
        override val properties get() = mapOf("replaced" to replaced.json)
    }
    /**
     * Dictation's microphone took [delayMs] to deliver its first sound while the bar already ran: what was said meanwhile
     * was lost (iOS `dictationSoundLate`).
     */
    data class DictationSoundLate(val delayMs: Long) : AnalyticsEvent("dictation_sound_late") {
        override val properties get() = mapOf("delay_ms" to JsonPrimitive(delayMs), "pill_shown" to JsonPrimitive(true))
    }
    /**
     * Something another app shared went to a bot (`ShareToBot`), was held for its offline computer, or failed ([error]
     * set only then): how many files, whether it had text, whether the bot came from Recent. Never names or content.
     */
    data class ShareSent(val outcome: ShareOutcome, val files: Int, val text: Boolean, val recent: Boolean, val error: ShareError? = null) :
        AnalyticsEvent("share_sent") {
        override val properties get() = mapOf("outcome" to outcome.json) + listOfNotNull(error?.let { "error" to it.json }) +
            mapOf("files" to JsonPrimitive(files), "text" to JsonPrimitive(text), "recent" to JsonPrimitive(recent))
    }
    /**
     * Files pasted into a message box, from its field's own Paste or its + menu: how many attached, or that none could
     * be read ([failure]). Never names or content (iOS `composerFilesPasted`).
     */
    data class ComposerFilesPasted(val from: PasteFrom, val files: Int, val failure: PasteFailure? = null) :
        AnalyticsEvent("composer_files_pasted") {
        override val properties get() = mapOf("from" to from.json, "files" to JsonPrimitive(files),
            "outcome" to JsonPrimitive(if (failure == null) "attached" else "failed")) + listOfNotNull(failure?.let { "error" to it.json })
    }
    /** The message box's camera card opened, + → Camera (iOS `composerCameraOpened`). */
    data object ComposerCameraOpened : AnalyticsEvent("composer_camera_opened")
    /**
     * The message box over an artifact opened out of its button, or folded back into it: what did that, and whether it held
     * an unsent message then, never its words (iOS `artifactBoxToggled`).
     */
    data class ArtifactBoxToggled(val open: Boolean, val by: ArtifactBoxToggle, val draft: Boolean) : AnalyticsEvent("artifact_box_toggled") {
        override val properties get() = mapOf("open" to JsonPrimitive(open), "by" to by.json, "draft" to JsonPrimitive(draft))
    }
    /**
     * The camera card closed: a photo attached, cancelled, or why it took none (access off, no camera, a failure's category),
     * with the lens it was on; never the photo (iOS `composerCameraClosed`).
     */
    data class ComposerCameraClosed(val ending: CameraEnding, val lens: CameraLens) : AnalyticsEvent("composer_camera_closed") {
        override val properties get() = mapOf("outcome" to ending.outcome.json, "lens" to lens.json) +
            listOfNotNull(ending.failure?.let { "error" to it.json })
    }
    /** A message box's saved draft came back without [files] of its files: their copies were gone (iOS `draftFilesRestoreFailed`). */
    data class DraftFilesRestoreFailed(val files: Int) : AnalyticsEvent("draft_files_restore_failed") {
        override val properties get() = mapOf("files" to JsonPrimitive(files))
    }
    /** Find in a conversation opened (iOS `conversationFindOpened`). */
    data object ConversationFindOpened : AnalyticsEvent("conversation_find_opened")
    /** A search in the find bar settled: whether it found anything, never the text (iOS `conversationFindSearched`). */
    data class ConversationFindSearched(val found: Boolean) : AnalyticsEvent("conversation_find_searched") {
        override val properties get() = mapOf("found" to JsonPrimitive(found))
    }
    /** A list's grouping or sort was switched (desktop `list_layout_changed`). */
    data class ListLayoutChanged(val list: LayoutList, val option: LayoutOption, val on: Boolean) : AnalyticsEvent("list_layout_changed") {
        override val properties get() = mapOf("list" to list.json, "option" to option.json, "on" to JsonPrimitive(on))
    }
    /** A folded Threads heading showed a coral mark, once per app session (iOS `threadsHeadingMark`): whose thread gave it and whether
     *  its computer shows bot threads' status. `bot` with it off is the folded-heading bug: 0 since its fix. */
    data class ThreadsHeadingMark(val source: ThreadOrigin, val botStatus: Boolean) : AnalyticsEvent("threads_heading_mark") {
        override val properties get() = mapOf("source" to JsonPrimitive(source.wire), "bot_status" to JsonPrimitive(botStatus))
    }
    /** A drop on the Bots list didn't hold (iOS `botDragRefused`, desktop `bot_drag_refused`). `grouped = false` is the merged-list bug
     *  (Group by computer off): 0 since its fix. */
    data class BotDragRefused(val grouped: Boolean) : AnalyticsEvent("bot_drag_refused") {
        override val properties get() = mapOf("grouped" to JsonPrimitive(grouped))
    }
    /** New group chat, with more than one computer: one got the group, or why bots can't share one, each reason once while the form is
     *  open (iOS `groupPlaced`, desktop `group_placed`). */
    data class GroupPlaced(val placement: GroupPlacement, val computers: Int) : AnalyticsEvent("group_placed") {
        override val properties get() = placement.properties + ("computers" to JsonPrimitive(computers))
    }
    /** The Threads list moved as a computer's first answer came after launch (iOS `threadListMovedOnOpen`). The `_without_copy`
     *  causes are the reorder-on-open bug fixed in 2.58.1: they fire only on a launch with no saved copy yet. */
    data class ThreadListMovedOnOpen(val cause: ThreadListMove) : AnalyticsEvent("thread_list_moved_on_open") {
        override val properties get() = mapOf("cause" to cause.json)
    }
    /** The Bots list said *No bots yet* of a computer that had bots still to send (iOS `botListEmptyEarly`): the bug of a list that doesn't wait. */
    data object BotListEmptyEarly : AnalyticsEvent("bot_list_empty_early")
    /** The Bots list's Hidden section was unfolded ([open]) or folded, on this device (iOS `hiddenSectionToggled`). */
    data class HiddenSectionToggled(val open: Boolean) : AnalyticsEvent("hidden_section_toggled") {
        override val properties get() = mapOf("open" to JsonPrimitive(open))
    }
    /** A hidden bot was shown in the Bots list again, from its row's menu in the Hidden section (iOS `botUnhidden(.list)`). */
    data object BotUnhiddenFromList : AnalyticsEvent("bot_unhidden") {
        override val properties get() = mapOf("source" to JsonPrimitive("list"))
    }
    /** The message box took a command out whole: Backspace at the end of its capsule, a skill's or any command leading the box
     *  (iOS `skillChipRemoved`). [leading]: it led the box (`place: start`), else it stood later in the text (`text`). [several]:
     *  the field reported more than one character gone at once (`deleted: several`, two quick Backspaces). Never which command. */
    data class SkillChipRemoved(val leading: Boolean, val several: Boolean) : AnalyticsEvent("skill_chip_removed") {
        override val properties get() = mapOf("place" to JsonPrimitive(if (leading) "start" else "text"),
            "deleted" to JsonPrimitive(if (several) "several" else "one"))
    }
    /** A sent message in a chat starting with a `/command` found no bot to read its commands from, so its bubble drew them as
     *  text (iOS `commandBubbleUnresolved`). Always `where: chat`: a thread's row is drawn with its bot ([PlainMessageRow]). */
    data object CommandBubbleUnresolved : AnalyticsEvent("command_bubble_unresolved") {
        override val properties get() = mapOf("where" to JsonPrimitive("chat"))
    }
    /** A picture in a chat took another place than was kept for it, so the rows around it moved: nothing had said its size
     *  (`unknown`: an older computer's message, the first time this phone shows it), or what had was [wrong]. Once a picture
     *  (iOS `chatPictureMoved`). */
    data class ChatPictureMoved(val wrong: Boolean) : AnalyticsEvent("chat_picture_moved") {
        override val properties get() = mapOf("size" to JsonPrimitive(if (wrong) "wrong" else "unknown"))
    }
    /** Scrolling a chat stuttered: its frames came late for more of the time than the eye forgives. Once per opened chat, with
     *  whether its bot worked meanwhile (iOS `chatScrollStuttered`). */
    data class ChatScrollStuttered(val stutter: ScrollStutter, val working: Boolean) : AnalyticsEvent("chat_scroll_stuttered") {
        override val properties get() = mapOf("late" to JsonPrimitive(stutter.wire), "working" to JsonPrimitive(working))
    }
    /** Glass turned light by itself, once per start of the app and [reason] (iOS `glassLightened`). */
    data class GlassLightened(val reason: LightGlassReason) : AnalyticsEvent("glass_lightened") {
        override val properties get() = mapOf("reason" to JsonPrimitive(reason.wire))
    }
    /** Frames kept taking too long to draw with light glass too (#347): what is left to lighten isn't the glass. */
    data object DrawingStillSlow : AnalyticsEvent("drawing_still_slow")
    /** The keyboard was still up a second after a drag down or a tap on empty ground ([by]) should have put it away (iOS
     *  `keyboardStayed`). */
    data class KeyboardStayed(val by: KeyboardGesture) : AnalyticsEvent("keyboard_stayed") {
        override val properties get() = mapOf("by" to JsonPrimitive(by.wire))
    }
    /** For a second a message box had less room than its line and its buttons take, so some of them were cut ([tellsWhenCut]). */
    data object MessageBoxCut : AnalyticsEvent("message_box_cut")
    /** A plan thread's plan was shown in its sheet ([version]: the one shown; iOS `planViewed`). Never its text. */
    data class PlanViewed(val version: Int) : AnalyticsEvent("plan_viewed") {
        override val properties get() = mapOf("version" to JsonPrimitive(version))
    }
    /** A plan link under a thread's bar was tapped: the thread it names ([to]) and whether it opened over the thread the link
     *  is on ([stacked]), so Back returns there; it opened in that thread's place until 2.58.1 (iOS `planLinkOpened`). */
    data class PlanLinkOpened(val to: PlanLink, val stacked: Boolean) : AnalyticsEvent("plan_link_opened") {
        override val properties get() = mapOf("to" to to.json, "stacked" to JsonPrimitive(stacked))
    }
    /**
     * A Plan item (+ → Plan, or `/plan` in the list) chosen where the bot's chat opens no plan thread: why (the host's
     * `planUnavailable.reason`) and where (iOS `planUnavailable`). The host's own `plan_unavailable` counts its refusals.
     */
    data class PlanUnavailable(val reason: String, val at: PlanUnavailableAt) : AnalyticsEvent("plan_unavailable") {
        override val properties get() = mapOf("reason" to JsonPrimitive(reason), "at" to at.json)
    }
    /** A quote at the top of a message was tapped: whether the quoted message was loaded and came into view (iOS `quoteOpened`). */
    data class QuoteOpened(val found: Boolean) : AnalyticsEvent("quote_opened") {
        override val properties get() = mapOf("found" to JsonPrimitive(found))
    }
    /** A tap on a conversation's capsule: [found] false when it has no page here to open. [concluded]: that round had
     *  brought a conclusion or an outcome (which shows in place when not [found]). */
    data class ConversationOpened(val found: Boolean, val concluded: Boolean) : AnalyticsEvent("conversation_opened") {
        override val properties get() = mapOf("found" to JsonPrimitive(found), "concluded" to JsonPrimitive(concluded))
    }
    /** The line that stands for talks which brought nothing, for the records a round began with or for the steps that led
     *  to an answer was opened; [count]: how many it stands for (iOS `conversationUnfolded`). */
    data class ConversationUnfolded(val what: FoldedRows, val count: Int) : AnalyticsEvent("conversation_unfolded") {
        override val properties get() = mapOf("what" to what.json, "count" to JsonPrimitive(count))
    }
    /** A member's line about a task it started in a group was tapped: whether its thread was still there to open (iOS `groupTaskOpened`). */
    data class GroupTaskOpened(val found: Boolean) : AnalyticsEvent("group_task_opened") {
        override val properties get() = mapOf("found" to JsonPrimitive(found))
    }
    /** A routine's line in the chat was tapped; [count]: how many runs it stands for (iOS `routineNoticeOpened`). */
    data class RoutineNoticeOpened(val count: Int) : AnalyticsEvent("routine_notice_opened") {
        override val properties get() = mapOf("count" to JsonPrimitive(count))
    }
    /** A manager's `Created bot …` line was tapped, which opens the new bot's chat (iOS `createdBotOpened`). */
    data object CreatedBotOpened : AnalyticsEvent("created_bot_opened")
    /** The line answered requests fold to was opened: how many it stands for (iOS `requestsOpened`). */
    data class RequestsOpened(val count: Int) : AnalyticsEvent("requests_opened") {
        override val properties get() = mapOf("count" to JsonPrimitive(count))
    }
    /** Settings › Chat › Show routine runs was switched on this device (iOS `routineRunsShown`). */
    data class RoutineRunsShown(val on: Boolean) : AnalyticsEvent("routine_runs_shown") {
        override val properties get() = mapOf("on" to JsonPrimitive(on))
    }
    /** A bot's fallbacks (or its threads') were put in another order in its settings form (iOS `fallbackReordered`):
     *  dragged, or with TalkBack. */
    data class FallbackReordered(val via: ReorderVia) : AnalyticsEvent("fallback_reordered") {
        override val properties get() = mapOf("via" to via.json)
    }
    /** A fallback was removed at the bottom of its model panel (iOS `fallbackRemoved`); [left]: how many the list still has. */
    data class FallbackRemoved(val left: Int) : AnalyticsEvent("fallback_removed") {
        override val properties get() = mapOf("left" to JsonPrimitive(left))
    }
    /** An agent's row in a bot's settings was tapped, which opens its model panel (iOS `agentPanelOpened`): which agent it was. */
    data class AgentPanelOpened(val place: AgentPanelPlace) : AnalyticsEvent("agent_panel_opened") {
        override val properties get() = mapOf("place" to place.json)
    }
    /** A row of a task that needs the user was opened (iOS `needsYouOpened`): its thread, or the chat at its card,
     *  found or not. */
    data class NeedsYouOpened(val target: NeedsYouTarget) : AnalyticsEvent("needs_you_opened") {
        override val properties get() = mapOf("target" to target.json)
    }
    /** A row of a bot's threads outside its seats was opened (iOS `outsideThreadOpened`): a thread that takes no seat, or a
     *  group chat. */
    data class OutsideThreadOpened(val kind: OutsideThreadKind) : AnalyticsEvent("outside_thread_opened") {
        override val properties get() = mapOf("kind" to kind.json)
    }
    /** A tap on a computer's heading in the bot list: what it did (iOS `computerHeadingTapped`). */
    data class ComputerHeadingTapped(val target: ComputerHeadingTarget) : AnalyticsEvent("computer_heading_tapped") {
        override val properties get() = mapOf("target" to target.json)
    }
    /** The drawer closed again (iOS `drawerUsed`): which list it showed, what had opened it, and what closed it. */
    data class DrawerUsed(val list: DrawerList, val by: DrawerOpening, val ended: DrawerEnd) : AnalyticsEvent("drawer_used") {
        override val properties get() = mapOf("list" to list.json, "by" to by.json, "ended" to ended.json)
    }
    /** The window has room for the list and the page beside each other, where there is no drawer (iOS `sidebarShown`): as the app starts, or made so. */
    data object SidebarShown : AnalyticsEvent("sidebar_shown")
    /** A finger slid along the row of tabs (iOS `tabsSlid`, which also says how its lens was drawn): whether another tab was [picked]. */
    data class TabsSlid(val picked: Boolean) : AnalyticsEvent("tabs_slid") {
        override val properties get() = mapOf("picked" to JsonPrimitive(picked))
    }
    /** The model panel was opened from a message box at rest (iOS `messageBoxModelOpened`): by what. */
    data class MessageBoxModelOpened(val by: MessageBoxModel) : AnalyticsEvent("message_box_model_opened") {
        override val properties get() = mapOf("by" to by.json)
    }
    /** What was opened from a message box that was written in closed (iOS `messageBoxReturned`): whether the [writing] went on. */
    data class MessageBoxReturned(val writing: Boolean) : AnalyticsEvent("message_box_returned") {
        override val properties get() = mapOf("writing" to JsonPrimitive(writing))
    }
    /** A new thread was asked for (iOS `newThreadOpened`): where. */
    data class NewThreadOpened(val by: NewThreadPlace) : AnalyticsEvent("new_thread_opened") {
        override val properties get() = mapOf("by" to by.json)
    }
    /** The thread the Threads tab was to show isn't on its computer any more (iOS `threadGone`): where it came from. */
    data class ThreadGone(val from: AwaitedThread) : AnalyticsEvent("thread_gone") {
        override val properties get() = mapOf("from" to from.json)
    }
    /** A search on the More tab ended (iOS `moreSearched`): a result was opened from it, or it was closed with
     *  words in it and nothing opened; [error] only with [MoreSearch.Failed]. Never the words. */
    data class MoreSearched(val outcome: MoreSearch, val error: MoreSearchError? = null) : AnalyticsEvent("more_searched") {
        override val properties get() = mapOf("outcome" to outcome.json) + listOfNotNull(error?.let { "error" to it.json })
    }
    /** The notice that a bot would keep two memories (its harness's own and Codync's), answered: turned on or not
     *  (iOS `memoryBothOnAnswered`). */
    data class MemoryBothOnAnswered(val confirmed: Boolean) : AnalyticsEvent("memory_both_on_answered") {
        override val properties get() = mapOf("confirmed" to JsonPrimitive(confirmed))
    }
}

/** One of a property's catalog values, as sent. */
internal interface CatalogValue { val wire: String }

/** What a tap on a computer's heading did (`computer_heading_tapped`'s `target`). */
internal enum class ComputerHeadingTarget(override val wire: String) : CatalogValue { Fold("fold"), Reconnect("reconnect") }

/** What the drawer shows, also as `drawer_used`'s `list`: bots, or on the Threads tab threads. */
internal enum class DrawerList(override val wire: String) : CatalogValue { Bots("bots"), Threads("threads") }

/** What had opened the drawer (`drawer_used`'s `by`). */
internal enum class DrawerOpening(override val wire: String) : CatalogValue { Swipe("swipe"), Button("button") }

/** What closed the drawer (`drawer_used`'s `ended`): a tapped row, its New thread, the page taken back without either, or something
 *  else that a link, an alert or a shortcut opened. */
internal enum class DrawerEnd(override val wire: String) : CatalogValue { Row("row"), New("new"), Closed("closed"), Left("left") }

/** Where a new thread was asked for (`new_thread_opened`'s `by`): the + over the thread list, or a second tap on the Threads tab. */
internal enum class NewThreadPlace(override val wire: String) : CatalogValue { Drawer("drawer"), Tab("tab") }

/** Where the thread that is gone came from (`thread_gone`'s `from`): the one shown last, or a tapped notification's. */
internal enum class AwaitedThread(override val wire: String) : CatalogValue { Launch("launch"), Notification("notification") }

/** How a search on the More tab ended (`more_searched`'s `outcome`): the kind of result opened, or closed over
 *  results, over none, or while something couldn't be answered. */
internal enum class MoreSearch(override val wire: String) : CatalogValue {
    Workflow("workflow"), Agent("agent"), Skill("skill"), Connector("connector"), Left("left"), Nothing("nothing"), Failed("failed")
}

/** Why it failed (`more_searched`'s `error`): the computer couldn't be reached, or it could and got no skills or
 *  connectors to list. */
internal enum class MoreSearchError(override val wire: String) : CatalogValue { Unreachable("unreachable"), Catalog("catalog") }

/** How a bot's fallbacks were put in another order (`fallback_reordered`'s `via`). */
internal enum class ReorderVia(override val wire: String) : CatalogValue { Drag("drag"), Accessibility("accessibility") }
/** How looking at another agent's models ended (`agent_browsed`'s `outcome`). */
internal enum class AgentBrowse(override val wire: String) : CatalogValue { Picked("picked"), Left("left") }
/** Whose agent `agent_panel_opened` is for: the bot's own, one of its fallbacks, its threads' (or one of theirs), or dreaming's. */
internal enum class AgentPanelPlace(override val wire: String) : CatalogValue {
    Agent("agent"), Fallback("fallback"), Threads("threads"), ThreadFallback("thread_fallback"), Dreaming("dreaming")
}
/** Which row outside the thread limit was opened (`outside_thread_opened`'s `kind`). */
internal enum class OutsideThreadKind(override val wire: String) : CatalogValue { Thread("thread"), Reply("reply"), Question("question") }
/** [AnalyticsEvent.ConversationUnfolded]'s `what`. */
internal enum class FoldedRows(override val wire: String) : CatalogValue { Talks("talks"), Records("records"), Steps("steps") }
internal enum class PlanLink(override val wire: String) : CatalogValue { Working("working"), Plan("plan") }

/** [AnalyticsEvent.PlanUnavailable]'s `at`: the + menu's Plan, or `/plan` picked from the list or sent bare. */
internal enum class MessageBoxModel(override val wire: String) : CatalogValue { Fallback("fallback"), Action("action") }
internal enum class PlanUnavailableAt(override val wire: String) : CatalogValue { Menu("menu"), Command("command") }
/** Why the Threads list moved on open (`thread_list_moved_on_open`'s `cause`). */
internal enum class ThreadListMove(override val wire: String) : CatalogValue {
    StatusWithoutCopy("status_without_copy"), StatusSwitched("status_switched"), OlderWithoutCopy("older_without_copy");

    companion object {
        /** The first hello's switch ([now]) against the one the list opened sorted by ([shown], from the copy [cached]): null when they agree. */
        fun status(shown: Boolean, cached: Boolean?, now: Boolean): ThreadListMove? =
            if (shown == now) null else if (cached == null) StatusWithoutCopy else StatusSwitched

        /** The first page since launch ([opening]) onto a list that listed none: null unless it brought rows. */
        fun older(opening: Boolean, listed: Boolean, paged: Boolean): ThreadListMove? = OlderWithoutCopy.takeIf { opening && !listed && paged }
    }
}

internal enum class NeedsYouTarget(override val wire: String) : CatalogValue { Thread("thread"), Card("card"), NoCard("no_card") }

private val CatalogValue.json get() = JsonPrimitive(wire)

internal enum class NotificationAccess(override val wire: String) : CatalogValue {
    Allowed("allowed"), Denied("denied"), NotAsked("not_asked");

    companion object {
        /** Android 13+ asks; before that, notifications are on until turned off. */
        fun of(context: Context) = when {
            notificationsAllowed(context) -> Allowed
            Build.VERSION.SDK_INT >= 33 && !PushPreferences.asked(context) -> NotAsked
            else -> Denied
        }
    }
}

internal enum class OnboardingStep(override val wire: String) : CatalogValue { Welcome("welcome"), Choose("choose"), Install("install"), Scan("scan"), Cloud("cloud") }

internal enum class OnboardingVia(override val wire: String) : CatalogValue { Paired("paired"), Account("account"), Cloud("cloud"), Skipped("skipped") }

internal enum class SignInProvider(override val wire: String) : CatalogValue { Apple("apple"), Google("google"), GitHub("github"), Hosted("hosted") }

/** The signed-out pairings' keys at sign-in: [Moved] with them, or listed to be scanned again ([Rescan]). */
/** Which side a version refusal asks to update (`channel_version_refused`'s `needs`). */
internal enum class UpdateSide(override val wire: String) : CatalogValue { Host("host"), App("app") }

/** Why the phone's copy of a computer started over (`mirror_started_over`'s `cause`): another host database, or its revision went back. */
internal enum class MirrorReset(override val wire: String) : CatalogValue { OtherHost("other_host"), HostRewound("host_rewound") }

/** When it did (`mirror_started_over`'s `during`): on the link's hello, or in the event stream. */
internal enum class MirrorResetMoment(override val wire: String) : CatalogValue { Connect("connect"), Stream("stream") }

/** How a slow roster read ended (`roster_read_slow`'s `outcome`): it finished, or the computer stopped sending. */
internal enum class RosterReadOutcome(override val wire: String) : CatalogValue { Finished("finished"), Stalled("stalled") }

internal enum class MovedKeys(override val wire: String) : CatalogValue { Moved("moved"), Rescan("rescan") }

/** Why Google Play's in-app review failed, from its `ReviewErrorCode`. */
internal enum class ReviewFailure(override val wire: String) : CatalogValue {
    NoPlayStore("no_play_store"), InvalidRequest("invalid_request"), Internal("internal"), Other("other");

    companion object {
        fun of(error: Throwable): ReviewFailure = when ((error as? ReviewException)?.errorCode) {
            ReviewErrorCode.PLAY_STORE_NOT_FOUND -> NoPlayStore
            ReviewErrorCode.INVALID_REQUEST -> InvalidRequest
            ReviewErrorCode.INTERNAL_ERROR -> Internal
            else -> Other
        }
    }
}

internal enum class SignInFailure(override val wire: String) : CatalogValue {
    Cancelled("cancelled"), Timeout("timeout"), Verification("verification"), Error("error")
}

/** What a sign-in that ended in [SignInFailure.Error] ran into, the same on every client (iOS `SignInCause`). */
internal enum class SignInCause(override val wire: String) : CatalogValue {
    NotConfigured("not_configured"), NotReady("not_ready"), Network("network"), Refused("refused"), Provider("provider"), Other("other");

    companion object {
        /**
         * A Clerk failure: [provider] when the provider's page sent a refusal back on the redirect, [answered] when Clerk
         * itself replied with an error; a network failure anywhere in [cause]'s chain otherwise.
         */
        fun of(cause: Throwable?, provider: Boolean, answered: Boolean): SignInCause = when {
            provider -> Provider
            cause != null && generateSequence(cause) { it.cause }.any { it is IOException } -> Network
            answered -> Refused
            else -> Other
        }
    }
}

/** [Saved]; [Refused]: the cloud or the provider turned the key down (what to fix was shown); [Failed]: anything else. */
internal enum class CloudKeyOutcome(override val wire: String) : CatalogValue {
    Saved("saved"), Refused("refused"), Failed("failed");

    companion object {
        fun of(error: Throwable): CloudKeyOutcome = if (error is CloudError && error.code == "keyRefused") Refused else Failed
    }
}

/** [Created]; [Refused]: the cloud said what to fix (`409`: the limit, no key, no provider chosen; or `keyRefused`); [Failed]: anything else. */
internal enum class CloudCreateOutcome(override val wire: String) : CatalogValue {
    Created("created"), Refused("refused"), Failed("failed");

    companion object {
        fun of(error: Throwable): CloudCreateOutcome =
            if (error is CloudError && (error.status == 409 || error.code == "keyRefused")) Refused else Failed
    }
}

/** `imported`; `refused`: the cloud said what to fix (the limit, the key); `failed`: anything else. */
internal enum class CloudImportOutcome(override val wire: String) : CatalogValue {
    Imported("imported"), Refused("refused"), Failed("failed");

    companion object {
        fun of(error: Throwable): CloudImportOutcome = if (CloudCreateOutcome.of(error) == CloudCreateOutcome.Refused) Refused else Failed
    }
}

internal enum class CloudRenameOutcome(override val wire: String) : CatalogValue {
    Renamed("renamed"), Failed("failed")
}

/** [Deleted]; [Refused]: the cloud said no (`409`: its snapshots while it sleeps); [Failed]: anything else. */
internal enum class CloudDeleteOutcome(override val wire: String) : CatalogValue {
    Deleted("deleted"), Refused("refused"), Failed("failed");

    companion object {
        fun of(error: Throwable): CloudDeleteOutcome = if (error is CloudError && error.status == 409) Refused else Failed
    }
}

/** [Removed]; [Refused]: the cloud said no (`409`: a computer still runs on that provider); [Failed]: anything else. */
internal enum class CloudRemoveOutcome(override val wire: String) : CatalogValue {
    Removed("removed"), Refused("refused"), Failed("failed");

    companion object {
        fun of(error: Throwable): CloudRemoveOutcome = if (error is CloudError && error.status == 409) Refused else Failed
    }
}

internal enum class AddToAccountFailure(override val wire: String) : CatalogValue {
    Declined("declined"), Certificate("certificate"), Unreachable("unreachable"), Other("other");

    companion object {
        fun of(error: Throwable): AddToAccountFailure = when {
            error is HostError && error.message == "The computer stayed out of this account." -> Declined
            error is HostError && error.message.startsWith("Couldn't confirm your Codync account") -> Certificate
            error is HostError -> Other
            error is CloudError -> if (error.isTransient) Unreachable else Other
            error is IOException && error.message == "Connect to the internet to pair, so Codync can confirm your account." -> Certificate
            error is IOException -> Unreachable
            else -> Other
        }
    }
}

internal enum class PairingFailure(override val wire: String) : CatalogValue {
    NotPairingLink("not_pairing_link"), OutdatedHost("outdated_host"), Invalid("invalid"), Expired("expired"), Unauthorized("unauthorized"),
    Unreachable("unreachable"), Timeout("timeout"), UpgradeRequired("upgrade_required"), Other("other");

    companion object {
        fun of(error: Throwable): PairingFailure = when {
            error is PairingStop -> Other
            error is PairingProblem -> when (error.kind) {
                PairingProblem.Kind.NotPairingLink -> NotPairingLink
                PairingProblem.Kind.OutdatedHost -> OutdatedHost
                PairingProblem.Kind.Invalid -> Invalid
            }
            // 400: a host from before Android phones turns the platform down. 403: the code expired or was used, or the
            // computer turned this phone away (another account, declined, an account it couldn't confirm), as on iOS.
            error is HostError -> when (error.status) {
                400 -> OutdatedHost
                403 -> if (error.message.startsWith("This pairing code expired")) Expired else Unauthorized
                426 -> UpgradeRequired
                else -> Other
            }
            // The cloud answered (a short code that's spent, an account it couldn't confirm): as on iOS.
            error is CloudError -> Other
            // The computer's keys don't match the code's.
            error is SecurityException -> Unauthorized
            error.isTimeout -> Timeout
            error is IOException -> Unreachable
            else -> Other
        }
    }
}

/** What a pairing that failed as [PairingFailure.Other] ran into, the same on both phones (iOS `PairingCause`). */
internal enum class PairingCause(override val wire: String) : CatalogValue {
    NoCertificate("no_certificate"), NoDirectAddress("no_direct_address"), ShortCodeNeedsAccount("short_code_needs_account"),
    Cloud("cloud"), Host("host"), Decode("decode"), Other("other");

    companion object {
        fun of(error: Throwable): PairingCause = when (error) {
            is PairingStop -> error.why
            is CloudError -> Cloud
            is HostError -> Host
            is kotlinx.serialization.SerializationException -> Decode
            else -> Other
        }
    }
}

/** A pairing this phone stops before it reaches the computer, and why. */
internal class PairingStop(val why: PairingCause, message: String) : IOException(message)

/** A deadline or a socket timeout anywhere in the chain. */
internal val Throwable.isTimeout: Boolean
    get() = generateSequence(this) { it.cause }.any { it is InterruptedIOException || it is TimeoutCancellationException }

internal enum class PairedVia(override val wire: String) : CatalogValue { Qr("qr"), Link("link"), Account("account") }

internal enum class PairingLinkAnswer(override val wire: String) : CatalogValue { Pair("pair"), Cancel("cancel") }

internal enum class AccessFailure(override val wire: String) : CatalogValue { Denied("denied"), Expired("expired"), Cancelled("cancelled") }

internal enum class PromptSource(override val wire: String) : CatalogValue { Settings("settings"), Widgets("widgets"), Automatic("automatic") }

/** An alert's kind; `category` is the host's `AlertKind` the push carries. */
internal enum class NotificationKind(override val wire: String, val category: String) : CatalogValue {
    Done("done", "done"), NeedsInput("needs_input", "needsInput"), Failed("failed", "failed");

    companion object {
        fun of(category: String): NotificationKind? = entries.firstOrNull { it.category == category }
    }
}

internal enum class PhoneSetting(override val wire: String) : CatalogValue { Push("push"), LiveActivities("live_activities") }

/** What an outbound link leads to (`install_command`: an install command copied; `install_link`: the website link copied). */
internal enum class OutboundLink(override val wire: String) : CatalogValue {
    Github("github"), Issues("issues"), AppStore("app_store"), Demo("demo"), Tailscale("tailscale"), Privacy("privacy"), InstallCommand("install_command"),
    InstallLink("install_link"), WhatsNewFilm("whats_new_film"), Docs("docs"), PullRequest("pull_request"), Markdown("markdown"), BareUrl("bare_url"),
}

internal enum class LayoutList(override val wire: String) : CatalogValue { Bots("bots"), Threads("threads") }

internal enum class LayoutOption(override val wire: String) : CatalogValue {
    Folder("folder"), Bot("bot"), Computer("computer"), Status("status"), Activity("activity")
}

internal enum class PreviewError(override val wire: String) : CatalogValue { Load("load"), Content("content") }

internal enum class DevServerUse(override val wire: String) : CatalogValue { Open("open"), Copy("copy") }
/** [Discarded]: its X. [Paused]: Android's recognizer heard the end of a sentence. [Interrupted]: another chat, a call or the camera. */
internal enum class DictationOutcome(override val wire: String) : CatalogValue {
    Stopped("stopped"), Sent("sent"), Discarded("discarded"), Paused("paused"), Interrupted("interrupted"), Failed("failed"),
}
/** The button Call took the place of, in the message box. */
internal enum class CallReplaced(override val wire: String) : CatalogValue { Interrupt("interrupt"), Stop("stop"), Send("send") }
internal enum class DictationPhase(override val wire: String) : CatalogValue { Listening("listening"), Transcribing("transcribing") }
internal enum class VoiceNoteFailure(override val wire: String) : CatalogValue { Load("load"), Playback("playback") }

internal enum class PasteFrom(override val wire: String) : CatalogValue { Field("field"), Menu("menu") }
/** What opened the message box over an artifact (its button, or a draft left in it) or folded it away (the box's own button, Back, or a message sent). */
internal enum class ArtifactBoxToggle(override val wire: String) : CatalogValue { Button("button"), Draft("draft"), Back("back"), Sent("sent") }
internal enum class PasteFailure(override val wire: String) : CatalogValue { Unreadable("unreadable") }

/** How a visit to the composer's camera card ended (`composer_camera_closed`'s `outcome`). */
internal enum class CameraOutcome(override val wire: String) : CatalogValue {
    Attached("attached"), Cancelled("cancelled"), Denied("denied"), Unavailable("unavailable"), Failed("failed")
}
/** The camera card's lens (`composer_camera_closed`'s `lens`). */
internal enum class CameraLens(override val wire: String) : CatalogValue { Back("back"), Front("front") }
/**
 * Why the camera card gave no photo (`composer_camera_closed`'s `error`): the camera wouldn't start, the shot failed, it
 * couldn't become a JPEG, or it is past the attachment limit.
 */
internal enum class CameraFailure(override val wire: String) : CatalogValue { Start("start"), Capture("capture"), Encode("encode"), TooLarge("too_large") }

internal enum class ShareOutcome(override val wire: String) : CatalogValue { Sent("sent"), Queued("queued"), Failed("failed") }

/**
 * What stopped a share on Android: a file it couldn't copy in ([Read]), or the message it couldn't hand to the chat
 * ([Send]). The chat's own send reports the rest; the iPhone, sending from its share sheet, also has the catalog's others.
 */
internal enum class ShareError(override val wire: String) : CatalogValue { Read("read"), Send("send") }

internal enum class VoiceEngineKind(override val wire: String) : CatalogValue {
    OnDevice("on_device"), OpenAI("openai"), Gemini("gemini"),
    /** A provider's speech-to-text and text-to-speech (`CloudSpeechEngine`), not its realtime model. */
    Cloud("cloud"),
}

internal enum class ImageAction(override val wire: String) : CatalogValue {
    Zoom("zoom"), CopyImage("copy_image"), CopyName("copy_name"), Download("download"),
}

/** Where a picture action was done: the full-size viewer, or a picture's long-press menu in a chat or the Library. */
internal enum class ImageFrom(override val wire: String) : CatalogValue { Viewer("viewer"), Menu("menu") }

/** Why a picture action failed: its file isn't there, couldn't be read, the clipboard refused it, or a download failed. */
internal enum class ImageError(override val wire: String) : CatalogValue {
    Unavailable("unavailable"), Convert("convert"), Clipboard("clipboard"), Transfer("transfer")
}

/** Why a chat file's save failed: another download was running, the download broke, Downloads refused the copy, or no
 *  share sheet opened; with what its card says (a broken download says the host's reason when it gives one). */
internal enum class FileSaveError(override val wire: String, val message: String) : CatalogValue {
    Busy("busy", "Finish the current download first."), Transfer("transfer", "Couldn't download the file."),
    Write("write", "Couldn't save the file to Downloads."), Share("share", "Couldn't open the share sheet.")
}

/** Where a connector's detail sheet opened: the Extensions page's catalog, the search over the phones' cards, or a chat's connection request. */
internal enum class ConnectorFrom(override val wire: String) : CatalogValue { Extensions("extensions"), Search("search"), Chat("chat") }

/** What a connector's detail sheet showed as it opened. */
internal enum class ConnectorState(override val wire: String) : CatalogValue {
    NotConnected("not_connected"), Connected("connected"), NeedsSignIn("needs_sign_in"), NeedsRuntime("needs_runtime"),
}

/** What a Connect tap did: showed where it runs and its keys, installed it, or started its sign-in. */
internal enum class ConnectStep(override val wire: String) : CatalogValue { Setup("setup"), Install("install"), SignIn("sign_in") }

/** How a Connect ended: connected, its sign-in cancelled (the sheet stays as it was), or failed at [Failed.step]. */
internal sealed class ConnectOutcome(override val wire: String) : CatalogValue {
    data object Connected : ConnectOutcome("connected")
    data object Cancelled : ConnectOutcome("cancelled")
    data class Failed(val step: ConnectFailure) : ConnectOutcome("failed")
}

/** Why a connector's sign-in opened no page: another one was still under way, or nothing on the phone opens links. */
internal enum class SignInUnopened(override val wire: String) : CatalogValue { NotStarted("not_started"), NoBrowser("no_browser") }

/** Which step of a Connect failed. */
internal enum class ConnectFailure(override val wire: String) : CatalogValue { Install("install"), SignIn("sign_in"), Verify("verify"), Other("other") }

/** `screen_viewed` values (the catalog's *Screens* table, iOS/Android column). */
internal enum class AnalyticsScreen(override val wire: String) : CatalogValue {
    Bots("bots"), State("state"), Chat("chat"), BotDetails("bot_details"), Memory("memory"),
    Routines("routines"), Marketplace("marketplace"), Settings("settings"), Computers("computers"), Usage("usage"),
    Account("account"), Pairing("pairing"), VoiceSettings("voice_settings"), RemoteScreen("remote_screen"), OwnBrowser("own_browser"), BrowserSessions("browser_sessions"),
    Library("library"), Artifact("artifact"), Network("network"), BotComputer("bot_computer"), Thread("thread"), NewThread("new_thread"), AllWork("all_work"), ThreadUsage("thread_usage"),
    Workflows("workflows"), Workflow("workflow"), WorkflowRun("workflowRun"), WorkflowStep("workflowStep"), More("more"),
}
