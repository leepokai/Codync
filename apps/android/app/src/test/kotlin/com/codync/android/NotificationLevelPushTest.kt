package com.codync.android

import com.codync.android.core.NotificationLevel
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test

class NotificationLevelPushTest {
    @Test fun `registration says the level`() {
        val body = PushDelivery.registration("ticket", "https://relay", "Pixel", "key", "local", NotificationLevel.Needed)
        assertEquals("needed", body.getValue("level").jsonPrimitive.content)
        assertEquals("ticket", body.getValue("ticket").jsonPrimitive.content)
    }
}
