package com.codync.android

import com.codync.android.core.*
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.*
import org.junit.Test

class ConnectionPresentationTest {
    private val computer = Computer("fixture", "Studio", "fixture")
    private fun state(link: LinkState, computer: Computer = this.computer) = AppState(computer, loading = false, connection = link, actualConnection = link)
    private fun context(cloud: List<CloudComputer> = emptyList(), computers: List<Computer> = listOf(computer)) = AccountContext(
        account = AccountState(configured = false), loading = false, setupComplete = true, computers = computers, cloudComputers = cloud)
    private fun cloud(id: String, online: Boolean, name: String = "Studio") = CloudComputer(id, name, "key", online = online)
    private fun stale(link: LinkState, cloud: List<CloudComputer> = emptyList(), others: List<AppState> = emptyList()) =
        context(cloud).isStale(state(link), others)
    private fun statusText(state: AppState) = statusText(state) { "Yesterday" }
    private fun computerStatusText(state: AppState, stale: Boolean) = computerStatusText(state, stale) { "Yesterday" }

    @Test fun eachConnectionReadsAsOnIPhone() {
        val revoked = LinkState.Failed("This device isn't allowed on Studio anymore.", 403)
        val cases = listOf(
            LinkState.Ready(HostRoute.Relay) to Triple("Online", "Connected", "Connected through Cloudflare"),
            LinkState.Ready(HostRoute.Direct) to Triple("Online", "Connected", "Connected over Wi-Fi or Tailscale"),
            LinkState.Connecting to Triple("Connecting…", "Connecting…", "Connecting"),
            LinkState.ComputerOffline(null) to Triple("Offline", "Offline", "Offline"),
            LinkState.Failed("Connection closed.") to Triple("Can't reach", "Offline", "Offline"),
            revoked to Triple(revoked.message, "No access", "No access"),
        )
        for ((link, words) in cases) {
            assertEquals(words.first, statusText(state(link)))
            assertEquals(words.second, connectionLabel(state(link)))
            assertEquals(words.third, connectionDescription(state(link)))
        }
        val custom = computer.copy(cloud = "https://relay.example.com")
        assertEquals("Connected through Private relay (relay.example.com)", connectionDescription(state(LinkState.Ready(HostRoute.Relay), custom)))
        assertEquals("Connected through Cloudflare", connectionDescription(state(LinkState.Ready(HostRoute.Relay), computer.copy(cloud = "https://api.codync.dev"))))
        assertEquals("relay.example.com", relayHost("https://relay.example.com/"))
        assertEquals(null, relayHost("https://dev-api.codync.dev"))
        assertEquals("[2001:db8::1]:8443", relayHost("https://[2001:db8::1]:8443"))
        assertEquals("[2001:db8::1]", relayHost("https://[2001:db8::1]"))
        assertEquals("Private relay (relay.example.com)", routeLabel(HostRoute.Relay, "https://relay.example.com"))
        assertEquals("Cloudflare", routeLabel(HostRoute.Relay, "https://api.codync.dev"))
        assertEquals("Wi-Fi/Tailscale", routeLabel(HostRoute.Direct, "https://relay.example.com"))
        assertEquals("Private relay first", routeShortTitle(ConnectionRoute.CloudflareFirst, "https://relay.example.com"))
        assertEquals("Cloudflare first", routeShortTitle(ConnectionRoute.CloudflareFirst, "https://api.codync.dev"))
    }

    @Test fun anOfflineComputerSaysWhenItWasLastSeen() {
        assertEquals("Offline · seen 5", statusText(state(LinkState.ComputerOffline(5))) { "$it" })
    }

    @Test fun aComputerRestartingForAnUpdateAskedHereReadsAsUpdating() {
        val asked = HostUpdate.Requested(System.currentTimeMillis())
        val restarting = state(LinkState.Failed("Connection closed.")).copy(hostUpdate = asked)
        assertTrue(restarting.isUpdating)
        assertEquals("Updating…", statusText(restarting))
        assertFalse(state(LinkState.Ready(HostRoute.Direct)).copy(hostUpdate = asked).isUpdating)
        val longAgo = HostUpdate.Requested(System.currentTimeMillis() - HOST_UPDATE_WAIT_MS - 1)
        assertEquals("Can't reach", statusText(restarting.copy(hostUpdate = longAgo)))
    }

    @Test fun aComputerBehindTheAppNeedsAnUpdate() {
        val online = state(LinkState.Ready(HostRoute.Direct)).copy(hello = buildJsonObject { put("version", "2.0.0"); put("minApp", "2.0.0") })
        assertEquals("Needs update", statusText(online))
        assertEquals("Needs update", connectionLabel(online))
        assertEquals("Needs update", connectionDescription(online))
    }

    @Test fun onlyAComputerThatAnswersIsWithinReach() {
        fun why(state: AppState) = state.outOfReach { "Yesterday" }
        val online = state(LinkState.Ready(HostRoute.Direct))
        assertNull(why(online))
        assertEquals("Offline", why(state(LinkState.ComputerOffline(null))))
        assertEquals("Connecting…", why(state(LinkState.Connecting)))
        assertEquals("Needs update", why(online.copy(hello = buildJsonObject { put("version", "2.0.0"); put("minApp", "2.0.0") })))
    }

    @Test fun theBotListSaysSomethingOfAComputerOnlyWhileItCantBeReachedOrUsed() {
        fun said(state: AppState, stale: Boolean = false) = state.trouble(stale) { "Yesterday" }
        val ready = state(LinkState.Ready(HostRoute.Relay))
        assertNull(said(ready))
        assertNull("asked for the first time", said(state(LinkState.Connecting)))
        assertEquals("Offline · seen Yesterday", said(state(LinkState.ComputerOffline(5))))
        assertEquals("Older copy of this computer · Offline", said(state(LinkState.ComputerOffline(null)), stale = true))
        assertEquals("Can't reach", said(state(LinkState.Failed("Connection closed."))))
        assertEquals("Needs update", said(ready.copy(hello = buildJsonObject { put("version", "2.0.0"); put("minApp", "2.0.0") })))
    }

    @Test fun aCloudComputerSleepsUpdatesItselfOrFails() {
        fun cloudState(link: LinkState, machine: String) = state(link).copy(cloudHosting = CloudPlacement("boat", "Boat", "EU", machine))
        val asleep = cloudState(LinkState.ComputerOffline(null), "stopped")
        assertEquals("Sleeping · wakes when you message", statusText(asleep))
        assertEquals("Sleeping", connectionLabel(asleep))
        assertEquals("Cloud computer failed", statusText(cloudState(LinkState.Failed("Connection closed."), "failed")))
        assertEquals("Connecting…", statusText(cloudState(LinkState.Connecting, "stopped")))
        assertTrue(asleep.isAsleep)
        assertFalse(cloudState(LinkState.Connecting, "stopped").isAsleep)
        // The relay waking it: on its way, not offline. The account list's `starting` alone isn't (the relay's word wins).
        val waking = cloudState(LinkState.ComputerOffline(null, waking = true), "running")
        assertEquals("Waking the computer…", statusText(waking))
        assertEquals("Waking the computer…", connectionLabel(waking))
        assertTrue(waking.isWaking && waking.isAsleep && !waking.unreachable)
        assertFalse(waking.canReconnect)
        // Reconnect: offline or unreachable, not without access.
        assertTrue(state(LinkState.ComputerOffline(null)).canReconnect && state(LinkState.Failed("Connection closed.")).canReconnect)
        assertFalse(state(LinkState.Failed("Revoked", 403)).canReconnect)
        assertEquals("Offline", statusText(cloudState(LinkState.ComputerOffline(null), "starting")))
        assertEquals("Offline", statusText(cloudState(LinkState.ComputerOffline(null), "running")))
        // An action waits out the relay waking it, and only that.
        assertNull(cantWait(LinkState.ComputerOffline(null, waking = true)))
        assertNull(cantWait(LinkState.Connecting))
        assertEquals("The computer is offline.", cantWait(LinkState.ComputerOffline(null))?.message)
        assertEquals(403, (cantWait(LinkState.Failed("Revoked", 403)) as HostError).status)
        assertEquals("Still waking the computer: try again in a moment.", waitedTooLong(LinkState.ComputerOffline(null, waking = true)).message)
        assertEquals("Can't reach the computer. Check that it's on, then try again.", waitedTooLong(LinkState.ComputerOffline(null)).message)
        val behind = cloudState(LinkState.Ready(HostRoute.Relay), "running").copy(hello = buildJsonObject { put("version", "2.0.0") })
        assertTrue(behind.cloudUpdating)
        assertEquals("Updating…", statusText(behind))
        // An update that never landed stops reading as under way (#802).
        val stalled = behind.copy(cloudUpdateStalled = true)
        assertTrue(stalled.awaitsCloudUpdate)
        assertFalse(stalled.cloudUpdating)
        assertEquals("Needs update", statusText(stalled))
        // The wait runs only while the link holds: a computer restarting to update, or asleep, starts it again.
        assertTrue(behind.cloudUpdateWaitRuns)
        assertFalse(behind.copy(connection = LinkState.Connecting).cloudUpdateWaitRuns)
        assertFalse(behind.copy(connection = LinkState.ComputerOffline(null)).cloudUpdateWaitRuns)
    }

    @Test fun theCloudTurningThisAppAwayAsksForAnUpdate() {
        val floor = state(LinkState.Failed("Update Codync: security fix.", 426))
        assertEquals(VersionMismatch.AppFloor("Update Codync: security fix."), floor.mismatch)
        assertEquals("Needs update", statusText(floor))
        assertEquals(VersionMismatch.AppFloor("Fix"), state(LinkState.Ready(HostRoute.Direct)).copy(appFloor = "Fix").mismatch)
    }

    @Test fun aComputerRefusingThisAppsChannelNamesTheSideToUpdate() {
        // A host from before 2.58.1 names no version: update Codync on that computer, with no Update now over a channel it refused.
        val canUpdate = buildJsonObject { put("version", "2.57.0"); put("canUpdate", true) }
        val old = state(LinkState.Failed("Update Codync on that computer.", 426, VersionRefusal(null, null))).copy(hello = canUpdate)
        assertEquals(VersionMismatch.UpdateHost(null, VersionMismatch.MIN_HOST), old.mismatch)
        assertFalse(old.canUpdateHost)
        assertEquals("Needs update", statusText(old))
        assertFalse(old.canReconnect)
        assertTrue(cantWait(old.connection) is VersionRefused)
        // A newer host names its minApp above this app: update this app.
        val newer = state(LinkState.Failed("Update Codync to keep using it.", 426, VersionRefusal("99.0.0", "99.0.0")))
        assertEquals(VersionMismatch.UpdateApp("99.0.0"), newer.mismatch)
    }

    @Test fun theHeaderSummarizesTheComputers() {
        assertEquals("1 connected", connectionSummary(listOf(state(LinkState.Ready(HostRoute.Direct)))).filled())
        assertEquals("Connecting…", connectionSummary(listOf(state(LinkState.Connecting))).filled())
        assertEquals("No access", connectionSummary(listOf(state(LinkState.Failed("Revoked", 403)))).filled())
        assertEquals("1 offline", connectionSummary(listOf(state(LinkState.ComputerOffline(null)))).filled())
        assertEquals("Waking the computer…", connectionSummary(listOf(state(LinkState.ComputerOffline(null, waking = true)))).filled())
        assertEquals("Computers", connectionSummary(emptyList()).filled())
        val laptop = Computer("laptop", "Laptop", "laptop")
        assertEquals("2 connected", connectionSummary(listOf(state(LinkState.Ready(HostRoute.Direct)), state(LinkState.Ready(HostRoute.Relay), laptop))).filled())
        assertEquals("1/2 connected", connectionSummary(listOf(state(LinkState.Ready(HostRoute.Direct)), state(LinkState.ComputerOffline(null), laptop))).filled())
        assertEquals("2 offline", connectionSummary(listOf(state(LinkState.Failed("Revoked", 403)), state(LinkState.ComputerOffline(null), laptop))).filled())
    }

    @Test fun aComputerTurningThisPhoneAwayOrReplacedByANewIdentityIsStale() {
        assertTrue(stale(LinkState.Failed("Revoked", 403)))
        val offline = state(LinkState.ComputerOffline(null))
        assertTrue(stale(LinkState.ComputerOffline(null), listOf(cloud("new", online = true))))
        assertEquals("Older copy of this computer · Offline", computerStatusText(offline, stale = true))
        assertEquals("Offline", computerStatusText(offline, stale = false))
        assertFalse(stale(LinkState.ComputerOffline(null), listOf(cloud("new", online = false))))
        assertFalse(stale(LinkState.Ready(HostRoute.Direct), listOf(cloud("new", online = true))))
        val revoked = LinkState.Failed("Revoked", 403)
        assertEquals("Revoked", computerStatusText(state(revoked), stale(revoked, listOf(cloud("new", online = true)))))
    }

    @Test fun anOfflineComputerIsStaleWhenAnotherSavedComputerWithItsNameIsOnlineAndJoinedLater() {
        val namesake = Computer("new", "Studio", "new")
        val joined = listOf(cloud("new", online = false).copy(claimedAt = 100))
        // Paired here with its code only: the name decides.
        assertTrue(stale(LinkState.ComputerOffline(null), others = listOf(state(LinkState.Ready(HostRoute.Direct), namesake))))
        assertFalse(stale(LinkState.ComputerOffline(null), others = listOf(state(LinkState.ComputerOffline(null), namesake))))
        assertFalse(stale(LinkState.ComputerOffline(null), others = listOf(state(LinkState.Ready(HostRoute.Direct), namesake.copy(name = "Laptop")))))
        // It was last seen before the namesake joined the account: replaced; after: two machines.
        assertTrue(stale(LinkState.ComputerOffline(50), joined, listOf(state(LinkState.Ready(HostRoute.Direct), namesake))))
        assertFalse(stale(LinkState.ComputerOffline(200), joined, listOf(state(LinkState.Ready(HostRoute.Direct), namesake))))
        // Its own state among the others never makes it stale.
        assertFalse(stale(LinkState.ComputerOffline(null), others = listOf(state(LinkState.Ready(HostRoute.Direct)))))
    }

    @Test fun aComputerSeenAfterItsNamesakeJoinedTheAccountRunsBesideItAndIsNotStale() {
        val namesake = cloud("new", online = true).copy(claimedAt = 100)
        fun own(seen: Long) = cloud("fixture", online = false).copy(lastSeenAt = seen)
        // Its own account entry says when it was last seen.
        assertFalse(stale(LinkState.ComputerOffline(null), listOf(own(200), namesake)))
        assertTrue(stale(LinkState.ComputerOffline(null), listOf(own(50), namesake)))
        assertFalse(stale(LinkState.Failed("Connection closed."), listOf(own(200), namesake)))
        // Paired with its code only: the relay's last seen decides.
        assertFalse(stale(LinkState.ComputerOffline(200), listOf(namesake)))
        assertTrue(stale(LinkState.ComputerOffline(50), listOf(namesake)))
        // Without the namesake's join time, the name alone.
        assertTrue(stale(LinkState.ComputerOffline(200), listOf(cloud("new", online = true))))
    }

    @Test fun anOfflineAccountComputerNamedLikeTheCurrentOneIsAnOlderCopy() {
        val old = cloud("old", online = false)
        assertTrue(context(listOf(old)).isOlderCopy(old))
        assertFalse(context(listOf(old.copy(online = true))).isOlderCopy(old.copy(online = true)))
        assertFalse(context(listOf(old), computers = emptyList()).isOlderCopy(old))
        val renamed = cloud("old", online = false, name = "Laptop")
        assertFalse(context(listOf(renamed)).isOlderCopy(renamed))
        // Not paired here, but the new identity is online in the account.
        assertTrue(context(listOf(old, cloud("new", online = true)), computers = emptyList()).isOlderCopy(old))
        // Seen after the current one joined the account: two machines that share a name.
        val seen = old.copy(lastSeenAt = 200)
        assertFalse(context(listOf(seen, cloud("fixture", online = true).copy(claimedAt = 100))).isOlderCopy(seen))
        assertTrue(context(listOf(seen, cloud("fixture", online = true).copy(claimedAt = 300))).isOlderCopy(seen))
        // Two computers paired here: the older copy of the second one is found too.
        val laptop = Computer("laptop", "Laptop", "laptop")
        assertTrue(context(listOf(renamed), computers = listOf(computer, laptop)).isOlderCopy(renamed))
    }

    @Test fun aScreenThatCantShowSaysWhyInTheOrderTheOtherAppsCheck() {
        val asleep = state(LinkState.ComputerOffline(null)).copy(cloudHosting = CloudPlacement("boat", "Boat", "EU", "stopped"))
        assertEquals(null to "Waking the computer…", unavailableNotice(asleep))
        assertEquals(null to "Connecting to the screen…", unavailableNotice(state(LinkState.Connecting)))
        assertEquals("wifi.slash" to "This computer is offline.", unavailableNotice(state(LinkState.ComputerOffline(null))))
        val online = state(LinkState.Ready(HostRoute.Direct))
        assertEquals("arrow.down.circle", unavailableNotice(online).first)
        val off = ScreenState(platform = "linux")
        assertEquals("lock.display" to off.accessGuidance, unavailableNotice(online.copy(screen = off)))
    }
}
