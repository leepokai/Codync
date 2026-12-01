package com.codync.android.core

import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Test

class BotThreadStatusEventTest {
    private fun decode(json: String) = MirrorEvent.decode(WireJson.parseToJsonElement(json).jsonObject)

    @Test fun theSwitchFromAnotherDeviceIsHeard() {
        assertEquals(MirrorEvent.BotThreadStatus(true), decode("""{"type":"botThreadStatus","enabled":true}"""))
        assertEquals(MirrorEvent.BotThreadStatus(false), decode("""{"type":"botThreadStatus","enabled":false}"""))
        assertEquals(MirrorEvent.Ignored, decode("""{"type":"botThreadStatus"}"""))
    }
}
