package com.codync.android

import com.codync.android.core.CallQuality
import com.codync.android.core.CloudError
import com.codync.android.core.HostError
import com.codync.android.core.PairingProblem
import com.codync.android.core.VoiceFailureKind
import com.codync.android.core.VoiceStuck
import com.codync.android.design.KeyboardGesture
import com.codync.android.design.LightGlassReason
import java.io.IOException
import kotlinx.serialization.json.JsonObject
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test

class AnalyticsTest {
    @Test fun `the computer tag matches the host's hash`() {
        // sha256("codync-analytics:<id>")[0..8], as host/src/analytics.rs and the iPhone compute it.
        assertEquals("fbfcd4f4fe9f876c", Analytics.computerTag("tZ1WMzsVltt-fj7mUDwZsg"))
    }

    @Test fun `event properties encode as JSON booleans numbers and catalog strings`() {
        fun json(event: AnalyticsEvent) = JsonObject(event.properties).toString()
        assertEquals("""{"granted":true,"source":"automatic"}""", json(AnalyticsEvent.NotificationsAnswered(true, PromptSource.Automatic)))
        assertEquals("""{"notifications":"not_asked","widgets":2}""", json(AnalyticsEvent.AppOpened(NotificationAccess.NotAsked, 2)))
        // A widget count the launcher couldn't give is left out, not sent as null.
        assertEquals("""{"notifications":"allowed"}""", json(AnalyticsEvent.AppOpened(NotificationAccess.Allowed, null)))
        assertEquals("""{"level":"needed"}""", json(AnalyticsEvent.NotificationLevelSet(com.codync.android.core.NotificationLevel.Needed)))
        assertEquals("""{"setting":"live_activities","on":false}""", json(AnalyticsEvent.SettingChanged(PhoneSetting.LiveActivities, false)))
        assertEquals("""{"answer":"cancel"}""", json(AnalyticsEvent.PairingLinkAnswered(PairingLinkAnswer.Cancel)))
        assertEquals("""{"via":"link","computer":"fbfcd4f4fe9f876c"}""", json(AnalyticsEvent.ComputerPaired(PairedVia.Link, "tZ1WMzsVltt-fj7mUDwZsg")))
        assertEquals("{}", json(AnalyticsEvent.SignedOut))
        assertEquals("""{"reason":"declined"}""", json(AnalyticsEvent.AddToAccountFailed(AddToAccountFailure.Declined)))
        assertEquals("channel_version_refused", AnalyticsEvent.ChannelVersionRefused(UpdateSide.Host).name)
        assertEquals("""{"needs":"host"}""", json(AnalyticsEvent.ChannelVersionRefused.of(com.codync.android.core.VersionRefusal(null, null))))
        assertEquals("""{"needs":"app"}""", json(AnalyticsEvent.ChannelVersionRefused.of(com.codync.android.core.VersionRefusal("99.0.0", "99.0.0"))))
        // A cloud update that never landed (#802) says only that it stalled.
        assertEquals("cloud_update_stalled", AnalyticsEvent.CloudUpdateStalled.name)
        assertEquals("{}", json(AnalyticsEvent.CloudUpdateStalled))
        assertEquals("dev_server_action", AnalyticsEvent.DevServerAction(DevServerUse.Copy).name)
        assertEquals("""{"action":"copy"}""", json(AnalyticsEvent.DevServerAction(DevServerUse.Copy)))
        assertEquals("""{"outcome":"played"}""", json(AnalyticsEvent.VoiceNotePlayed(null)))
        assertEquals("""{"outcome":"failed","error":"load"}""", json(AnalyticsEvent.VoiceNotePlayed(VoiceNoteFailure.Load)))
        assertEquals("dictation_ended", AnalyticsEvent.DictationEnded(DictationOutcome.Sent, DictationPhase.Listening, null).name)
        assertEquals("""{"outcome":"sent","during":"listening","engine":"on_device"}""",
            json(AnalyticsEvent.DictationEnded(DictationOutcome.Sent, DictationPhase.Listening, null)))
        assertEquals("""{"outcome":"discarded","during":"transcribing","engine":"gemini"}""",
            json(AnalyticsEvent.DictationEnded(DictationOutcome.Discarded, DictationPhase.Transcribing, com.codync.android.core.VoiceProvider.Gemini)))
        assertEquals("call_press_ignored", AnalyticsEvent.CallPressIgnored(CallReplaced.Stop).name)
        assertEquals("""{"replaced":"stop"}""", json(AnalyticsEvent.CallPressIgnored(CallReplaced.Stop)))
        assertEquals("dictation_sound_late", AnalyticsEvent.DictationSoundLate(900).name)
        assertEquals("""{"delay_ms":900,"pill_shown":true}""", json(AnalyticsEvent.DictationSoundLate(900)))
        assertEquals("share_sent", AnalyticsEvent.ShareSent(ShareOutcome.Sent, 0, true, false).name)
        assertEquals("""{"outcome":"queued","files":0,"text":true,"recent":true}""", json(AnalyticsEvent.ShareSent(ShareOutcome.Queued, 0, true, true)))
        assertEquals("""{"outcome":"failed","error":"read","files":2,"text":false,"recent":false}""",
            json(AnalyticsEvent.ShareSent(ShareOutcome.Failed, 2, false, false, ShareError.Read)))
        assertEquals("composer_files_pasted", AnalyticsEvent.ComposerFilesPasted(PasteFrom.Field, 1).name)
        assertEquals("""{"from":"field","files":1,"outcome":"attached"}""", json(AnalyticsEvent.ComposerFilesPasted(PasteFrom.Field, 1)))
        assertEquals("""{"from":"menu","files":0,"outcome":"failed","error":"unreadable"}""",
            json(AnalyticsEvent.ComposerFilesPasted(PasteFrom.Menu, 0, PasteFailure.Unreadable)))
        assertEquals("artifact_box_toggled", AnalyticsEvent.ArtifactBoxToggled(open = true, ArtifactBoxToggle.Button, draft = false).name)
        assertEquals("""{"open":false,"by":"back","draft":true}""", json(AnalyticsEvent.ArtifactBoxToggled(open = false, ArtifactBoxToggle.Back, draft = true)))
        assertEquals("composer_camera_opened", AnalyticsEvent.ComposerCameraOpened.name)
        assertEquals("{}", json(AnalyticsEvent.ComposerCameraOpened))
        assertEquals("composer_camera_closed", AnalyticsEvent.ComposerCameraClosed(CameraEnding(CameraOutcome.Attached), CameraLens.Back).name)
        assertEquals("""{"outcome":"attached","lens":"back"}""",
            json(AnalyticsEvent.ComposerCameraClosed(CameraEnding(CameraOutcome.Attached), CameraLens.Back)))
        assertEquals("""{"outcome":"failed","lens":"front","error":"too_large"}""",
            json(AnalyticsEvent.ComposerCameraClosed(CameraEnding(CameraOutcome.Failed, CameraFailure.TooLarge), CameraLens.Front)))
        assertEquals("plan_unavailable", AnalyticsEvent.PlanUnavailable("agent", PlanUnavailableAt.Menu).name)
        assertEquals("""{"reason":"temp_folder","at":"command"}""", json(AnalyticsEvent.PlanUnavailable("temp_folder", PlanUnavailableAt.Command)))
        assertEquals("draft_files_restore_failed", AnalyticsEvent.DraftFilesRestoreFailed(2).name)
        assertEquals("""{"files":2}""", json(AnalyticsEvent.DraftFilesRestoreFailed(2)))
        assertEquals("review_requested", AnalyticsEvent.ReviewRequested(5).name)
        assertEquals("""{"prompts":5,"policy":"v2"}""", json(AnalyticsEvent.ReviewRequested(5)))
        assertEquals("review_request_failed", AnalyticsEvent.ReviewRequestFailed(ReviewFailure.NoPlayStore).name)
        assertEquals("""{"error":"no_play_store"}""", json(AnalyticsEvent.ReviewRequestFailed(ReviewFailure.NoPlayStore)))
        assertEquals(ReviewFailure.Other, ReviewFailure.of(IOException("no review")))
        assertEquals("""{"link":"install_link"}""", json(AnalyticsEvent.LinkOpened(OutboundLink.InstallLink)))
        assertEquals("""{"step":"choose"}""", json(AnalyticsEvent.OnboardingStepViewed(OnboardingStep.Choose)))
        assertEquals("""{"step":"cloud"}""", json(AnalyticsEvent.OnboardingStepViewed(OnboardingStep.Cloud)))
        assertEquals("""{"via":"cloud"}""", json(AnalyticsEvent.OnboardingCompleted(OnboardingVia.Cloud)))
        assertEquals("""{"action":"copy_image","from":"menu","outcome":"done"}""",
            json(AnalyticsEvent.ImagePreviewAction(ImageAction.CopyImage, ImageFrom.Menu)))
        assertEquals("""{"action":"zoom","from":"viewer","outcome":"done"}""", json(AnalyticsEvent.ImagePreviewAction(ImageAction.Zoom, ImageFrom.Viewer)))
        // `error` is only there when the action failed, and is one of the catalog's categories.
        for ((error, wire) in listOf(ImageError.Unavailable to "unavailable", ImageError.Convert to "convert", ImageError.Clipboard to "clipboard",
            ImageError.Transfer to "transfer")) {
            assertEquals("""{"action":"download","from":"viewer","outcome":"failed","error":"$wire"}""",
                json(AnalyticsEvent.ImagePreviewAction(ImageAction.Download, ImageFrom.Viewer, error)))
        }
        assertEquals("chat_file_saved", AnalyticsEvent.ChatFileSaved(FileDestination.Downloads).name)
        assertEquals("""{"to":"downloads","outcome":"done"}""", json(AnalyticsEvent.ChatFileSaved(FileDestination.Downloads)))
        assertEquals("""{"to":"share","outcome":"done"}""", json(AnalyticsEvent.ChatFileSaved(FileDestination.Share)))
        for ((error, wire) in listOf(FileSaveError.Busy to "busy", FileSaveError.Transfer to "transfer", FileSaveError.Write to "write",
            FileSaveError.Share to "share")) {
            assertEquals("""{"to":"downloads","outcome":"failed","error":"$wire"}""", json(AnalyticsEvent.ChatFileSaved(FileDestination.Downloads, error)))
        }
        assertEquals("connector_detail_opened", AnalyticsEvent.ConnectorDetailOpened(ConnectorFrom.Chat, ConnectorState.NeedsRuntime).name)
        assertEquals("""{"from":"chat","state":"needs_runtime"}""", json(AnalyticsEvent.ConnectorDetailOpened(ConnectorFrom.Chat, ConnectorState.NeedsRuntime)))
        assertEquals("drawer_used", AnalyticsEvent.DrawerUsed(DrawerList.Bots, DrawerOpening.Swipe, DrawerEnd.Row).name)
        assertEquals("""{"list":"bots","by":"swipe","ended":"row"}""", json(AnalyticsEvent.DrawerUsed(DrawerList.Bots, DrawerOpening.Swipe, DrawerEnd.Row)))
        assertEquals("""{"list":"threads","by":"button","ended":"new"}""", json(AnalyticsEvent.DrawerUsed(DrawerList.Threads, DrawerOpening.Button, DrawerEnd.New)))
        assertEquals("sidebar_shown", AnalyticsEvent.SidebarShown.name)
        assertEquals("{}", json(AnalyticsEvent.SidebarShown))
        assertEquals("message_box_model_opened", AnalyticsEvent.MessageBoxModelOpened(MessageBoxModel.Fallback).name)
        assertEquals("""{"by":"action"}""", json(AnalyticsEvent.MessageBoxModelOpened(MessageBoxModel.Action)))
        assertEquals("message_box_returned", AnalyticsEvent.MessageBoxReturned(true).name)
        assertEquals("""{"writing":false}""", json(AnalyticsEvent.MessageBoxReturned(false)))
        assertEquals("tabs_slid", AnalyticsEvent.TabsSlid(true).name)
        assertEquals("""{"picked":false}""", json(AnalyticsEvent.TabsSlid(false)))
        assertEquals("new_thread_opened", AnalyticsEvent.NewThreadOpened(NewThreadPlace.Tab).name)
        assertEquals("""{"by":"tab"}""", json(AnalyticsEvent.NewThreadOpened(NewThreadPlace.Tab)))
        assertEquals("thread_gone", AnalyticsEvent.ThreadGone(AwaitedThread.Notification).name)
        assertEquals("""{"from":"notification"}""", json(AnalyticsEvent.ThreadGone(AwaitedThread.Notification)))
        assertEquals("""{"from":"search","state":"connected"}""", json(AnalyticsEvent.ConnectorDetailOpened(ConnectorFrom.Search, ConnectorState.Connected)))
        assertEquals("more_searched", AnalyticsEvent.MoreSearched(MoreSearch.Skill).name)
        assertEquals("""{"outcome":"skill"}""", json(AnalyticsEvent.MoreSearched(MoreSearch.Skill)))
        assertEquals("""{"outcome":"failed","error":"unreachable"}""", json(AnalyticsEvent.MoreSearched(MoreSearch.Failed, MoreSearchError.Unreachable)))
        assertEquals("group_placed", AnalyticsEvent.GroupPlaced(GroupPlacement.Made(chosen = true), computers = 2).name)
        assertEquals("""{"outcome":"made","chosen":true,"computers":2}""", json(AnalyticsEvent.GroupPlaced(GroupPlacement.Made(chosen = true), computers = 2)))
        assertEquals("""{"outcome":"blocked","why":"account","computers":3}""",
            json(AnalyticsEvent.GroupPlaced(GroupPlacement.Blocked(GroupBarrier.Account), computers = 3)))
        assertEquals("connector_connect_tapped", AnalyticsEvent.ConnectorConnectTapped(ConnectorFrom.Extensions, ConnectStep.Setup).name)
        assertEquals("""{"from":"extensions","step":"sign_in"}""", json(AnalyticsEvent.ConnectorConnectTapped(ConnectorFrom.Extensions, ConnectStep.SignIn)))
        assertEquals("connector_connect_finished", AnalyticsEvent.ConnectorConnectFinished(ConnectorFrom.Chat, ConnectOutcome.Connected).name)
        assertEquals("""{"from":"extensions","outcome":"cancelled"}""", json(AnalyticsEvent.ConnectorConnectFinished(ConnectorFrom.Extensions, ConnectOutcome.Cancelled)))
        assertEquals("connector_sign_in_unopened", AnalyticsEvent.ConnectorSignInUnopened(SignInUnopened.NotStarted).name)
        assertEquals("""{"reason":"no_browser"}""", json(AnalyticsEvent.ConnectorSignInUnopened(SignInUnopened.NoBrowser)))
        // `error` is only there when the Connect failed.
        assertEquals("""{"from":"extensions","outcome":"failed","error":"sign_in"}""",
            json(AnalyticsEvent.ConnectorConnectFinished(ConnectorFrom.Extensions, ConnectOutcome.Failed(ConnectFailure.SignIn))))
        assertEquals("""{"computers":2,"keys":"moved"}""", json(AnalyticsEvent.SignedOutPairingsMoved(2, MovedKeys.Moved)))
        assertEquals("""{"computers":1,"keys":"rescan"}""", json(AnalyticsEvent.SignedOutPairingsMoved(1, MovedKeys.Rescan)))
        assertEquals("voice_call_left_chat", AnalyticsEvent.VoiceCallLeftChat.name)
        assertEquals("{}", json(AnalyticsEvent.VoiceCallLeftChat))
        assertEquals("""{"engine":"gemini","reconnects":1,"stuck":"none","failure":"connection","ready_ms":1200}""",
            json(AnalyticsEvent.VoiceCallQuality(VoiceEngineKind.Gemini, CallQuality.Report(1_200, 1, VoiceStuck.None, VoiceFailureKind.Connection))))
        // An engine that was never ready leaves `ready_ms` out.
        assertEquals("""{"engine":"on_device","reconnects":0,"stuck":"connecting","failure":"none"}""",
            json(AnalyticsEvent.VoiceCallQuality(VoiceEngineKind.OnDevice, CallQuality.Report(null, 0, VoiceStuck.Connecting, null))))
        // Google Search adds whether it was on and how many answers used it, never the query.
        assertEquals("""{"engine":"gemini","reconnects":0,"stuck":"none","failure":"none","ready_ms":900,"google_search":true,"searches":2}""",
            json(AnalyticsEvent.VoiceCallQuality(VoiceEngineKind.Gemini, CallQuality.Report(900, 0, VoiceStuck.None, null, 2))))
    }

    @Test fun `pairing failures map to the catalog's reasons`() {
        assertEquals(PairingFailure.NotPairingLink, PairingFailure.of(PairingProblem(PairingProblem.Kind.NotPairingLink)))
        assertEquals(PairingFailure.UpgradeRequired, PairingFailure.of(HostError(426, "Update")))
        assertEquals(PairingFailure.Expired, PairingFailure.of(HostError(403, "This pairing code expired. Show a new one on the computer.")))
        assertEquals(PairingFailure.Unauthorized, PairingFailure.of(HostError(403, "The computer didn't let this phone in.")))
        assertEquals(PairingFailure.Timeout, PairingFailure.of(IOException("Late", java.net.SocketTimeoutException())))
        assertEquals(PairingFailure.Unreachable, PairingFailure.of(IOException("Offline")))
        assertEquals(PairingFailure.Other, PairingFailure.of(IllegalArgumentException("Use Start over")))
        assertEquals(PairingFailure.Unauthorized, PairingFailure.of(SecurityException("This computer's identity changed.")))
    }

    @Test fun `a pairing that failed as other says what it ran into, as on the iPhone`() {
        fun json(error: Throwable) = JsonObject(AnalyticsEvent.PairingFailed.of(error).properties).toString()
        assertEquals("""{"reason":"other","cause":"no_direct_address"}""", json(PairingStop(PairingCause.NoDirectAddress, "No address")))
        assertEquals("""{"reason":"other","cause":"no_certificate"}""", json(PairingStop(PairingCause.NoCertificate, "Offline")))
        assertEquals("""{"reason":"other","cause":"short_code_needs_account"}""", json(PairingStop(PairingCause.ShortCodeNeedsAccount, "Sign in")))
        assertEquals("""{"reason":"other","cause":"cloud"}""", json(CloudError(404, "notFound")))
        assertEquals("""{"reason":"other","cause":"host"}""", json(HostError(500, "Broken")))
        assertEquals("""{"reason":"other","cause":"decode"}""", json(kotlinx.serialization.SerializationException("Bad JSON")))
        assertEquals("""{"reason":"other","cause":"other"}""", json(IllegalStateException("Odd")))
        // Other reasons carry no cause.
        assertEquals("""{"reason":"unreachable"}""", json(IOException("Offline")))
    }

    @Test fun `a sign-in error says what it ran into, never its text`() {
        assertEquals(SignInCause.Provider, SignInCause.of(IllegalStateException("access_denied"), provider = true, answered = false))
        assertEquals(SignInCause.Network, SignInCause.of(RuntimeException("Failed", java.net.UnknownHostException()), provider = false, answered = false))
        assertEquals(SignInCause.Refused, SignInCause.of(null, provider = false, answered = true))
        assertEquals(SignInCause.Other, SignInCause.of(null, provider = false, answered = false))
        assertEquals("""{"provider":"google","reason":"error","cause":"refused"}""",
            JsonObject(AnalyticsEvent.SignInFailed(SignInProvider.Google, SignInFailure.Error, SignInCause.Refused).properties).toString())
        assertEquals("""{"provider":"google","reason":"cancelled"}""",
            JsonObject(AnalyticsEvent.SignInFailed(SignInProvider.Google, SignInFailure.Cancelled).properties).toString())
    }

    @Test fun `a refused Boat key is told apart from a save that failed`() {
        assertEquals(CloudKeyOutcome.Refused, CloudKeyOutcome.of(CloudError(422, "keyRefused", "This key has expired. Make a new one.")))
        assertEquals(CloudKeyOutcome.Failed, CloudKeyOutcome.of(CloudError(429, "rateLimited")))
        assertEquals(CloudKeyOutcome.Failed, CloudKeyOutcome.of(IOException("Offline")))
        assertEquals("""{"outcome":"refused","provider":"instabox"}""", JsonObject(AnalyticsEvent.CloudKeySaved(CloudKeyOutcome.Refused, "instabox").properties).toString())
        assertEquals("""{"provider":"instabox"}""", JsonObject(AnalyticsEvent.CloudOfferOpened("instabox").properties).toString())
    }

    @Test fun `a cloud computer the cloud refuses is told apart from one that failed`() {
        val limit = CloudError(409, "conflict", "You can have up to 3 cloud computers. Delete one to make another.")
        assertEquals(CloudCreateOutcome.Refused, CloudCreateOutcome.of(limit))
        assertEquals(CloudCreateOutcome.Refused, CloudCreateOutcome.of(CloudError(422, "keyRefused", "This key has expired. Make a new one.")))
        assertEquals(CloudCreateOutcome.Failed, CloudCreateOutcome.of(CloudError(503, "providerUnavailable")))
        assertEquals(CloudCreateOutcome.Failed, CloudCreateOutcome.of(IOException("Offline")))
        val created = AnalyticsEvent.CloudComputerCreated(CloudCreateOutcome.Created, "boat")
        assertEquals("cloud_computer_created", created.name)
        assertEquals("""{"outcome":"created","provider":"boat"}""", JsonObject(created.properties).toString())
        val renamed = AnalyticsEvent.CloudComputerRenamed(CloudRenameOutcome.Failed)
        assertEquals("cloud_computer_renamed", renamed.name)
        assertEquals("""{"outcome":"failed"}""", JsonObject(renamed.properties).toString())
        val deleted = AnalyticsEvent.CloudComputerDeleted(CloudDeleteOutcome.Deleted, "boat")
        assertEquals("cloud_computer_deleted", deleted.name)
        assertEquals("""{"outcome":"deleted","provider":"boat"}""", JsonObject(deleted.properties).toString())
        val snapshots = AnalyticsEvent.CloudSnapshotsDeleted(CloudDeleteOutcome.Failed, "instabox")
        assertEquals("cloud_snapshots_deleted", snapshots.name)
        assertEquals("""{"outcome":"failed","provider":"instabox"}""", JsonObject(snapshots.properties).toString())
        val removed = AnalyticsEvent.CloudKeyRemoved(CloudRemoveOutcome.Removed, "boat")
        assertEquals("cloud_key_removed", removed.name)
        assertEquals("""{"outcome":"removed","provider":"boat"}""", JsonObject(removed.properties).toString())
        assertEquals(CloudDeleteOutcome.Refused, CloudDeleteOutcome.of(CloudError(409, "conflict", "It's asleep.")))
        assertEquals(CloudDeleteOutcome.Failed, CloudDeleteOutcome.of(CloudError(503, "providerUnavailable")))
        assertEquals(CloudRemoveOutcome.Refused, CloudRemoveOutcome.of(CloudError(409, "conflict")))
        assertEquals(CloudRemoveOutcome.Failed, CloudRemoveOutcome.of(IOException("Offline")))
    }

    @Test fun `an opened fold line counts what it stands for, a capsule whether it brought something`() {
        val talks = AnalyticsEvent.ConversationUnfolded(FoldedRows.Talks, 3)
        assertEquals("conversation_unfolded", talks.name)
        assertEquals("""{"what":"talks","count":3}""", JsonObject(talks.properties).toString())
        assertEquals("""{"what":"records","count":1}""", JsonObject(AnalyticsEvent.ConversationUnfolded(FoldedRows.Records, 1).properties).toString())
        assertEquals("""{"what":"steps","count":4}""", JsonObject(AnalyticsEvent.ConversationUnfolded(FoldedRows.Steps, 4).properties).toString())
        assertEquals("""{"found":true,"concluded":false}""", JsonObject(AnalyticsEvent.ConversationOpened(found = true, concluded = false).properties).toString())
    }

    @Test fun `a crash keeps its type and Codync frames but never its message`() {
        val error = IllegalStateException("secret prompt text")
        val properties = CrashReports.properties(error).toString()
        assert("IllegalStateException" in properties)
        assert("secret prompt text" !in properties)
    }

    @Test fun `an ANR is an AppHang error in the version that hung, as the iPhone's hangs are`() {
        val properties = JsonObject(CrashReports.hangProperties("2.57.3")).toString()
        assert(""""type":"AppHang"""" in properties)
        assert(""""${'$'}exception_level":"error"""" in properties)
        assert(""""process":"android"""" in properties)
        assert(""""app_version":"2.57.3"""" in properties)
    }

    @Test fun `only ANRs newer than the mark are sent, none on the first launch, and the mark moves to the newest exit`() {
        val exits = listOf(true to 300L, false to 400L, true to 100L)
        assert(CrashReports.newHangs(exits, since = null) == (0 to 400L))
        assert(CrashReports.newHangs(exits, since = 200L) == (1 to 400L))
        assert(CrashReports.newHangs(exits, since = 300L) == (0 to 400L))
        assert(CrashReports.newHangs(emptyList(), since = 500L) == (0 to 500L))
    }

    @Test fun `a session ends after half an hour idle or a day in all`() {
        val session = AnalyticsSession()
        val t0 = 1_800_000_000_000L
        val minute = 60_000L
        val first = session.id(t0)
        // A UUIDv7 whose first 48 bits are its start in milliseconds.
        assertEquals("%012x".format(t0) + "7", first.replace("-", "").take(13))
        assertEquals(first, session.id(t0 + 29 * minute))
        val start = t0 + 60 * minute
        val second = session.id(start)
        assert(second != first) { "idle for 31 minutes" }
        // Busy without a break: a new one once it has run for a day.
        var t = start
        while (t <= start + 24 * 60 * minute) { assertEquals(second, session.id(t)); t += 20 * minute }
        assert(session.id(t) != second)
    }
    @Test fun `a roster read is reported when it finished past the old limit or went quiet, and not otherwise`() {
        val quiet = IOException("The computer stopped sending its bots.",
            runBlocking { runCatching { withTimeout(1) { awaitCancellation() } }.exceptionOrNull() as TimeoutCancellationException })
        assertEquals(AnalyticsEvent.RosterReadSlow(RosterReadOutcome.Stalled, 41), AnalyticsEvent.RosterReadSlow.of(quiet, 41_500))
        assertEquals(AnalyticsEvent.RosterReadSlow(RosterReadOutcome.Finished, 25), AnalyticsEvent.RosterReadSlow.of(null, 25_000))
        assertEquals("""{"outcome":"finished","seconds":25}""", JsonObject(AnalyticsEvent.RosterReadSlow(RosterReadOutcome.Finished, 25).properties).toString())
        assertEquals(null, AnalyticsEvent.RosterReadSlow.of(null, 3_000))
        assertEquals(null, AnalyticsEvent.RosterReadSlow.of(IOException("The event subscription ended."), 30_000))
    }

    @Test fun `only a scroll late more than the eye forgives counts as a stutter`() {
        val second = 1_000_000_000L
        assertEquals(null, ScrollStutter.of(second / 2, second - 1))
        assertEquals(null, ScrollStutter.of(second / 100, 2 * second))
        assertEquals(ScrollStutter.Over10, ScrollStutter.of(second / 25, 2 * second))
        assertEquals(ScrollStutter.Over50, ScrollStutter.of(second / 5, 2 * second))
        assertEquals(0, ScrollStutter.late(second / 60))
        assertEquals("""{"late":"over_10","working":true}""", JsonObject(AnalyticsEvent.ChatScrollStuttered(ScrollStutter.Over10, true).properties).toString())
        assertEquals("""{"size":"unknown"}""", JsonObject(AnalyticsEvent.ChatPictureMoved(wrong = false).properties).toString())
    }

    @Test fun lightGlassSaysWhy() {
        val reasons = LightGlassReason.entries.map { JsonObject(AnalyticsEvent.GlassLightened(it).properties).toString() }
        assertEquals(listOf("""{"reason":"battery_saver"}""", """{"reason":"low_memory"}""", """{"reason":"slow_drawing"}"""), reasons)
    }

    @Test fun `a keyboard that stayed says what should have put it away`() {
        assertEquals("keyboard_stayed", AnalyticsEvent.KeyboardStayed(KeyboardGesture.Tap).name)
        val gestures = KeyboardGesture.entries.map { JsonObject(AnalyticsEvent.KeyboardStayed(it).properties).toString() }
        assertEquals(listOf("""{"by":"tap"}""", """{"by":"drag"}"""), gestures)
    }

    @Test fun `a cut message box says only that`() {
        assertEquals("message_box_cut", AnalyticsEvent.MessageBoxCut.name)
        assertEquals("{}", JsonObject(AnalyticsEvent.MessageBoxCut.properties).toString())
    }
}
