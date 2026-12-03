package com.codync.android

import com.codync.android.core.Resting
import com.codync.android.design.AppLanguage
import com.codync.android.design.translate
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class FallbackLinesTest {
    private val zhHant = Json.parseToJsonElement(File("../../ios/Kit/Sources/CodyncKit/Resources/Languages/zh-Hant.json").readText())
        .jsonObject.mapValues { it.value.jsonPrimitive.content }

    @Test fun `a rest line reads in the app's language`() {
        // The filled line goes through the catalog's "{time}" templates: a reworded line or key falls back to English.
        for (reason in listOf("usageLimit", "signedOut")) {
            val line = Resting(agent = "claude", reason = reason).line("3:00 PM")
            assertNotEquals(reason, line, translate(line, AppLanguage.ZhHant, false, zhHant))
        }
    }

    @Test fun `every fallback phrase of the message box, the threads and the settings is in the catalog`() {
        val keys = listOf("Switch back to {agent}", "Follow the bot", "Will resend at {time}", "Resent at {time}", "Resend cancelled",
            "Waiting: resends at {time}", "Resend when the limit resets",
            "When every agent of a bot is out of usage, its message waits and goes out again once the first limit resets. Off: it tries the agent that recovers first.",
            "Suggested", "Why another login?", "Another login", ABOUT_SUGGESTED, "On a fallback", "Recovered", "Waiting for a usage limit to reset")
        for (key in keys) assertTrue(key, key in zhHant)
    }
}
