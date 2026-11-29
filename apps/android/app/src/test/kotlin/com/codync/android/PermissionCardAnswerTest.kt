package com.codync.android

import com.codync.android.core.Entry
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The placeholder and the answer rows are Compose, and this module's Compose harness is androidTest, which needs a
 * device ([PermissionCardRenderTest] draws both). [drawsStoredApproval] is the seam [PermissionCard] uses to pick the
 * placeholder, so these cases pin which rows take it: every stub does, whatever status and options its head kept, and
 * only a row that is not a stub draws the answers.
 */
class PermissionCardAnswerTest {
    @Test fun `a stub draws the placeholder whatever status and options it kept`() {
        assertTrue(stub(status = "pending", options = choices("allow", "deny")).drawsStoredApproval)
        assertTrue(stub(status = "answered", options = choices("allow")).drawsStoredApproval)
        assertTrue(stub(status = null, options = null).drawsStoredApproval)
    }

    @Test fun `a whole pending row draws its answers instead of the placeholder`() {
        assertFalse("a row the window could read whole is the card, not a stub",
            entry(storedOnly = false, status = "pending", options = choices("allow")).drawsStoredApproval)
        assertFalse("an answered row is still the card", entry(storedOnly = false, status = "answered", options = null).drawsStoredApproval)
    }

    @Test fun `a row that is not an approval never draws a stored approval`() {
        val user = Entry("u-1", 1, "bot", 1, "user", data = buildJsonObject { put("text", "hello") })
        assertFalse(user.drawsStoredApproval)
    }

    @Test fun `a stub whose row could not be read stays the warning`() {
        val failed = stub(status = "pending", options = choices("allow")).let {
            it.copy(data = JsonObject(it.data + ("approvalReadFailed" to JsonPrimitive(true))))
        }
        assertTrue(failed.approvalReadFailed)
        assertTrue("a failed read is still a stub, so it is not answerable", failed.drawsStoredApproval)
    }

    private fun choices(vararg ids: String): JsonArray = buildJsonArray {
        for (id in ids) add(buildJsonObject {
            put("optionId", id)
            put("name", id)
            put("kind", "allow_once")
        })
    }

    private fun stub(status: String?, options: JsonArray?) = entry(storedOnly = true, status = status, options = options)

    private fun entry(storedOnly: Boolean, status: String?, options: JsonArray?): Entry {
        val data = buildJsonObject {
            if (storedOnly) put("storedOnly", true)
            put("text", "Large message kept in storage (40000 characters).")
            if (status != null) put("status", status)
            if (options != null) put("options", options)
        }
        return Entry("e-1", 1, "bot", 1, "permission", data = data)
    }
}
