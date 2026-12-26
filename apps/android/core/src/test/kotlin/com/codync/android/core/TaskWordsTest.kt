package com.codync.android.core

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TaskWordsTest {
    @Test fun `a task's words are its brief and what was said since, with who and when`() {
        val words = TaskWords.decode(Json.parseToJsonElement("""{"title":"Docs","by":"bot","name":null,"at":5,"brief":"Write them.","later":[
            {"by":"user","name":null,"at":null,"text":"short"},{"by":"app","name":"Linear","at":9,"text":"ship it"},{"by":"someone","at":10,"text":""}]}"""))!!
        assertEquals(TaskWords.Said(TaskWords.Who.Bot, null, 5, "Write them."), words.brief)
        assertEquals(listOf("short" to null, "ship it" to 9L), words.later.map { it.text to it.at })
        assertEquals(listOf("You", "Linear", "Ada"), (words.later + words.brief).map { said -> said.who("Ada") { it } })
        assertNull(TaskWords.decode(JsonNull))
    }
}
