package com.codync.android.screenshots

import androidx.test.core.app.ApplicationProvider
import com.codync.android.AccountContext
import com.codync.android.LaunchLayer
import com.codync.android.SavedAccount
import com.codync.android.WhatsNew
import com.codync.android.core.AccessTicket
import com.codync.android.core.CloudComputer
import com.codync.android.core.CloudCredential
import com.codync.android.core.CloudKeySetup
import com.codync.android.core.CloudMachine
import com.codync.android.core.CloudOffer
import com.codync.android.core.CloudPlacement
import com.codync.android.core.CloudProvider
import com.codync.android.core.CloudProviderOffer
import com.codync.android.core.ImportableMachine
import com.codync.android.design.CodyncTheme
import org.junit.Test

/** The first start, the account, and what comes from it: access to its computers and cloud computers. */
class StartScreensTest : Screens() {
    @Test fun launch() = screen { show { CodyncTheme(dark = it) { LaunchLayer(loading = true, caughtUp = false) {} } } }
    @Test fun welcome() = screen(paired = false)
    @Test fun pairing() = screen(1000, paired = false) { tap("Continue without an account") }
    @Test fun `pairing-scan`() = screen(paired = false) { tap("Continue without an account"); tap("Continue") }
    @Test fun `pairing-failed`() = screen(1250, paired = false) {
        unplug(); tap("Continue without an account"); tap("Continue"); type(link(computers[0])); tap("Pair")
    }
    @Test fun `choose-computer`() = screen(paired = false, account = ::choosing)
    @Test fun access() = screen(account = ::sharing) { openList(); tap(MANAGE); tap("Manage computers"); reach("Code"); tap("Code") }
    @Test fun `access-banner`() = screen(account = ::sharing)
    @Test fun `access-banner-list`() = screen(account = ::sharing) { openList() }
    @Test fun account() = screen { openList(); tap("Account") }
    @Test fun `account-signed-in`() = screen(account = ::signedIn) { openList(); tap("Account") }
    @Test fun `account-add`() = screen(account = ::signedIn) { openList(); tap("Account"); tap("Add account") }
    @Test fun `pair-another`() = screen { openList(); tap("Account"); tap("Scan a computer's code") }
    @Test fun `account-sign-out`() = screen(account = ::signedIn) { openList(); tap("Account"); tap("Sign out") }
    @Test fun `whats-new`() = try {
        screen {
            WhatsNew.start(ApplicationProvider.getApplicationContext(), seen = "0.0.0")
            settle()
        }
    } finally {
        // It's the process's, so the next screen would open under it.
        WhatsNew.isPresented = false
    }

    @Test fun `cloud-new`() = screen(paired = false, account = ::choosing) { tap("Start a cloud computer") }
    @Test fun `cloud-name`() = screen(paired = false, account = {
        choosing(it).copy(cloudImportable = mapOf("example" to listOf(ImportableMachine("vm-1", "build-box", "stopped"))))
    }) { tap("Start a cloud computer"); tap("Example Cloud") }
    @Test fun `cloud-key`() = screen(paired = false, account = ::choosing) { tap("Start a cloud computer"); tap("Other Cloud") }
    @Test fun `cloud-key-problem`() = screen(paired = false, account = ::choosing) { tap("Start a cloud computer"); tap("Third Cloud") }
    @Test fun `cloud-start`() = screen(paired = false, account = { choosing(it).copy(startedCloud = true, cloudOffer = offer(machine(null))) })
    @Test fun `cloud-computers`() = screen(3400, twist = { tell("""{"canJoinAccount": true}""") }, account = ::sharing) { openList(); tap(MANAGE); tap("Manage computers") }
    @Test fun `cloud-menu`() = screen(account = ::sharing) { openList(); tap(MANAGE); tap("Manage computers"); reach("Pair a computer"); tap("More") }
    @Test fun `cloud-saved-key`() = screen(account = ::sharing) {
        openList(); tap(MANAGE); tap("Manage computers"); reach("Pair a computer"); tap("More"); tap("Example Cloud API key"); tap("Use the command line instead")
    }
    @Test fun `access-revoke`() = screen(account = ::sharing) { openList(); tap(MANAGE); tap("Manage computers"); reach("Revoke"); tap("Revoke") }

    /** The code [computer] shows to pair with. */
    private fun link(computer: StoryComputer) = computer.paired().let {
        "codync-dev://pair?v=4&code=${"A".repeat(22)}&id=${it.id}&name=Studio&sk=${it.signKey}&urls=${it.urls.first()}"
    }

    private fun signedIn(app: AccountContext) = app.copy(withoutAccount = false, account = app.account.copy(userId = "user-1", multiple = true,
        accounts = listOf(SavedAccount("user-1", "session-1", "Personal", null), SavedAccount("user-2", "session-2", "Work", null))))

    private fun choosing(app: AccountContext) = signedIn(app).copy(cloudLoaded = true, cloudOffer = offer(), cloudComputers =
        Story.computers().map { CloudComputer(it.id, it.name, "", platform = "macos", online = true) })

    /** The account has one computer of each kind this phone can't use yet, and cloud computers. The first one here is just joining it. */
    private fun sharing(app: AccountContext) = signedIn(app).copy(cloudLoaded = true, cloudOffer = offer(machine("cloud-1"), machine(null)),
        cloudComputers = listOf(CloudComputer(STUDIO, "Studio", "", platform = "macos", online = true),
            CloudComputer("office", "Office", "", platform = "linux", online = true, access = "granted"),
            CloudComputer("before", "Mac mini", "", platform = "macos", online = false, lastSeenAt = Story.now - 5 * 86_400_000),
            CloudComputer("cloud-1", "Cloud computer", "", platform = "linux", online = false, cloud = CloudPlacement("example", "Example Cloud", "Frankfurt", "stopped"))),
        access = mapOf(STUDIO to AccessTicket("request-1", Story.now + 600_000, "••••••", STUDIO, "")),
        addingToAccount = mapOf(Story.computers().first().id to "••••••"))

    private fun offer(vararg machines: CloudMachine) = CloudOffer(machines.toList(), available = true, providers = listOf(
        CloudProvider("example", "Example Cloud", "Frankfurt", "ex_…", CloudKeySetup(KEYS, "example login\nexample keys create --name codync"), CloudCredential("ex_…9abc"),
            CloudProviderOffer("See the free plan", "New accounts start with 20 hours a month.", "https://example.com/plan"), "From $20 a month"),
        CloudProvider("other", "Other Cloud", "Tokyo", "ot_…", CloudKeySetup(KEYS, "", listOf("Open the keys page.", "Make a key and copy it.")), plan = "From $20 a month"),
        CloudProvider("third", "Third Cloud", "Oregon", "th_…", CloudKeySetup(KEYS, ""), CloudCredential("th_…5def", "This key was turned down. Replace it.", blocking = true))))

    private fun machine(computer: String?) = CloudMachine("machine-${computer ?: "new"}", if (computer == null) "Cloud computer 2" else "Cloud computer", "example",
        "Example Cloud", "Frankfurt", if (computer == null) "creating" else "running", computer, createdAt = Story.now)

    private companion object {
        const val STUDIO = "studio"
        const val KEYS = "https://example.com/keys"
        const val MANAGE = "Computers, 2 connected. Filter conversations"
    }
}
