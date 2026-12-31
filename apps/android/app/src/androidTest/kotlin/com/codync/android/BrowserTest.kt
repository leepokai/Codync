package com.codync.android

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.ParcelFileDescriptor
import androidx.test.filters.SdkSuppress
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.After
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** Takes github.com's links, as GitHub's own app does (this test package's manifest). */
class TakesGitHubLinks : Activity()

/** A sign-in's page opens in the browser on a phone where an app takes its site's links (#1900). */
@SdkSuppress(minSdkVersion = 31) // Before Android 12 the phone asked which app to open such a link in.
class BrowserTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val taker = instrumentation.context.packageName
    private val signIn = Intent(Intent.ACTION_VIEW, Uri.parse("https://github.com/login/device"))

    private fun shell(command: String): String =
        ParcelFileDescriptor.AutoCloseInputStream(instrumentation.uiAutomation.executeShellCommand(command)).bufferedReader().use { it.readText() }

    /** What the phone opens for [intent], as the system itself sees it: the app can't see the other packages. */
    private fun opened(intent: Intent) =
        shell("cmd package resolve-activity --brief -c ${Intent.CATEGORY_DEFAULT} ${intent.toUri(Intent.URI_INTENT_SCHEME)}").trim().lines().last()

    /** 2: the app's links to the site are approved, as they are for an app the site vouches for; 0: they aren't. */
    private fun takesLinks(state: Int) { shell("pm set-app-links --package $taker $state github.com") }

    @Before fun take() = takesLinks(2)
    @After fun leave() = takesLinks(0)

    @Test fun aSignInGoesToTheBrowserAndNotToTheAppThatTakesItsSitesLinks() {
        assertTrue("any other link: ${opened(signIn)}", opened(signIn).startsWith("$taker/"))
        val page = opened(browserOnly(signIn))
        assertTrue("a sign-in: $page", page.contains('/'))
        assertFalse("a sign-in: $page", page.startsWith("$taker/"))
    }
}
