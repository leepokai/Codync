package com.codync.android

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AgentModelsRequestTest {
    private fun request(refresh: Boolean = false, botId: String? = null) =
        body("backend" to "antigravity", "loginProfile" to null, "botId" to botId)
            .let { if (refresh) JsonObject(it + ("refresh" to JsonPrimitive(true))) else it }

    @Test fun aSharedListNamesOnlyItsLogin() {
        assertEquals("""{"backend":"antigravity"}""", request().toString())
        assertTrue(request(refresh = true).containsKey("refresh"))
    }

    @Test fun oneBotsPermissionsNameThatBot() {
        assertEquals(JsonPrimitive("bot-7"), request(botId = "bot-7")["botId"])
        assertNull(request()["botId"])
    }
}
