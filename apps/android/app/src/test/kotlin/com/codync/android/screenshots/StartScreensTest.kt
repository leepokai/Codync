package com.codync.android.screenshots

import com.codync.android.AccountContext
import com.codync.android.SavedAccount
import com.codync.android.core.AccessTicket
import com.codync.android.core.CloudComputer
import com.codync.android.core.CloudCredential
import com.codync.android.core.CloudKeySetup
import com.codync.android.core.CloudMachine
import com.codync.android.core.CloudOffer
import com.codync.android.core.CloudProvider
import org.junit.Test

/** The first start, the account, and what comes from it: access to its computers and cloud computers. */
class StartScreensTest : Screens() {
    @Test fun welcome() = screen(paired = false)
    @Test fun pairing() = screen(paired = false) { tap("Continue without an account") }
    @Test fun `pairing-scan`() = screen(paired = false) { tap("Continue without an account"); tap("Continue") }
    @Test fun `choose-computer`() = screen(paired = false, account = ::choosing)
    @Test fun access() = screen(account = ::sharing) { tap(MANAGE); tap("Manage computers"); reach("Code"); tap("Code") }
    @Test fun `access-banner`() = screen(account = ::sharing)
    @Test fun account() = screen { tap("Switch account") }
    @Test fun `account-signed-in`() = screen(account = ::signedIn) { tap("Switch account") }
    @Test fun `account-sign-out`() = screen(account = ::signedIn) { tap("Switch account"); tap("Sign out") }

    @Test fun `cloud-new`() = screen(paired = false, account = ::choosing) { tap("Start a cloud computer") }
    @Test fun `cloud-name`() = screen(paired = false, account = ::choosing) { tap("Start a cloud computer"); tap("Example Cloud") }
    @Test fun `cloud-key`() = screen(paired = false, account = ::choosing) { tap("Start a cloud computer"); tap("Other Cloud") }
    @Test fun `cloud-start`() = screen(paired = false, account = { choosing(it).copy(startedCloud = true, cloudOffer = offer(machine(null))) })
    @Test fun `cloud-computers`() = screen(account = ::sharing) { tap(MANAGE); tap("Manage computers"); reach("Pair a computer") }

    private fun signedIn(app: AccountContext) = app.copy(withoutAccount = false, account = app.account.copy(userId = "user-1", multiple = true,
        accounts = listOf(SavedAccount("user-1", "session-1", "sam@example.com", null), SavedAccount("user-2", "session-2", "work@example.com", null))))

    private fun choosing(app: AccountContext) = signedIn(app).copy(cloudLoaded = true, cloudOffer = offer(), cloudComputers =
        Story.computers().map { CloudComputer(it.id, it.name, "", platform = "macos", online = true) })

    /** The account has a computer this phone asked for, and cloud computers. */
    private fun sharing(app: AccountContext) = signedIn(app).copy(cloudLoaded = true, cloudOffer = offer(machine("cloud-1"), machine(null)),
        cloudComputers = listOf(CloudComputer(STUDIO, "Studio", "", platform = "macos", online = true)),
        access = mapOf(STUDIO to AccessTicket("request-1", Story.now + 600_000, "123456", STUDIO, "")))

    private fun offer(vararg machines: CloudMachine) = CloudOffer(machines.toList(), available = true, providers = listOf(
        CloudProvider("example", "Example Cloud", "Frankfurt", "ex_…", CloudKeySetup("https://example.com/keys", ""), CloudCredential("ex_…9abc"), plan = "From $20 a month"),
        CloudProvider("other", "Other Cloud", "Tokyo", "ot_…", CloudKeySetup("https://example.com/keys", "", listOf("Open the keys page.", "Make a key and copy it.")), plan = "From $20 a month")))

    private fun machine(computer: String?) = CloudMachine("machine-${computer ?: "new"}", if (computer == null) "Cloud computer 2" else "Cloud computer", "example",
        "Example Cloud", "Frankfurt", if (computer == null) "creating" else "running", computer, createdAt = Story.now)

    private companion object {
        const val STUDIO = "studio"
        const val MANAGE = "Computers, 2 connected. Filter conversations"
    }
}
