package com.codync.android.core

import kotlinx.serialization.EncodeDefault
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonPrimitive

/** What the user does in a bot's browser (`browserInput`, iOS `BrowserInput`). Places are parts of the picture, from 0 to 1. */
@Serializable sealed interface BrowserInput {
    @Serializable @SerialName("pointer") data class Pointer(val phase: String, val x: Double, val y: Double, val button: String, val count: Int) : BrowserInput
    @Serializable @SerialName("scroll") data class Scroll(val x: Double, val y: Double, val dx: Double, val dy: Double) : BrowserInput
    @Serializable @SerialName("text") data class Text(val text: String) : BrowserInput
    @Serializable @SerialName("key") data class Key(val key: String, val shift: Boolean) : BrowserInput
    @Serializable @SerialName("selectAll") data object SelectAll : BrowserInput
    @Serializable @SerialName("back") data object Back : BrowserInput
    @Serializable @SerialName("forward") data object Forward : BrowserInput
    @Serializable @SerialName("reload") data object Reload : BrowserInput
    @Serializable @SerialName("go") data class Go(val url: String) : BrowserInput
    @OptIn(ExperimentalSerializationApi::class)
    @Serializable @SerialName("dialog") data class Dialog(val accept: Boolean, @EncodeDefault(EncodeDefault.Mode.NEVER) val text: String? = null) : BrowserInput

    companion object {
        /** Keys that type nothing, by the name [ScreenControl] gives them; Return and Tab too. */
        private val KEYS = mapOf("return" to "Enter", "tab" to "Tab", "escape" to "Escape", "delete" to "Backspace", "forwardDelete" to "Delete",
            "left" to "ArrowLeft", "up" to "ArrowUp", "right" to "ArrowRight", "down" to "ArrowDown", "home" to "Home", "end" to "End",
            "pageUp" to "PageUp", "pageDown" to "PageDown")

        /** What an event of [ScreenControl] is to a page of [size], shown at [scale]. Empty for one the page doesn't get. */
        fun of(event: JsonObject, size: ScreenSize, scale: Double): List<BrowserInput> {
            fun number(name: String) = event[name]?.jsonPrimitive?.doubleOrNull ?: 0.0
            fun word(name: String) = event[name]?.jsonPrimitive?.contentOrNull
            val x = number("x") / size.width.coerceAtLeast(1.0)
            val y = number("y") / size.height.coerceAtLeast(1.0)
            fun pointer(phase: String, count: Int = 1) = Pointer(phase, x, y, word("button") ?: "left", count)
            return when (word("type")) {
                "click" -> (event["count"]?.jsonPrimitive?.intOrNull ?: 1).let { listOf(pointer("down", it), pointer("up", it)) }
                "down" -> listOf(pointer("down"))
                "move" -> listOf(pointer("drag"))
                "up" -> listOf(pointer("up"))
                // As far as the finger went on the picture, which is smaller than the page.
                "scroll" -> scale.coerceAtLeast(0.01).let { listOf(Scroll(x, y, number("dx") / it, number("dy") / it)) }
                "text" -> listOfNotNull(word("text")?.let(::Text))
                "key" -> listOfNotNull(key(word("key").orEmpty(), event["modifiers"]?.jsonArray.orEmpty().map { it.jsonPrimitive.content }))
                else -> emptyList()
            }
        }

        private fun key(name: String, modifiers: List<String>): BrowserInput? = when {
            name == "a" && ("cmd" in modifiers || "ctrl" in modifiers) -> SelectAll
            modifiers.any { it != "shift" } -> null
            else -> KEYS[name]?.let { Key(it, modifiers.isNotEmpty()) }
        }

        /** [queue] with [next] behind it. Only the last of several drags counts, and scrolling adds up, so a slow connection never
         *  falls behind. */
        fun queued(queue: List<BrowserInput>, next: BrowserInput): List<BrowserInput> {
            val last = queue.lastOrNull()
            return when {
                last is Pointer && next is Pointer && last.phase == "drag" && next.phase == "drag" -> queue.dropLast(1) + next
                last is Scroll && next is Scroll -> queue.dropLast(1) + next.copy(dx = last.dx + next.dx, dy = last.dy + next.dy)
                else -> queue + next
            }
        }
    }
}
