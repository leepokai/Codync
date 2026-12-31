package com.codync.android

import java.util.concurrent.ConcurrentHashMap

/**
 * The thread chats composed now, kept apart from the ones on screen: a chat in a hidden tab (a notification opened
 * another bot's chat over the Threads tab) still holds its thread's transcript, but nothing it shows is read.
 */
internal class ThreadViews {
    private val held = ViewCounts()
    private val shown = ViewCounts()

    /** One more thread chat holds [thread]'s transcript (the same thread can show under its bot's details over it). */
    fun open(thread: String) { held.add(thread) }

    /** A thread chat of [thread] closed; true once none holds it, so its transcript goes. */
    fun close(thread: String): Boolean = held.remove(thread)

    /** A thread chat of [thread] came on screen; true when it is the first, so what it shows is seen. */
    fun show(thread: String): Boolean = shown.add(thread)

    /** A thread chat of [thread] left the screen (its tab hid, or it closed). */
    fun hide(thread: String) { shown.remove(thread) }

    /** The threads on screen now: what they show is read. */
    val onScreen: Set<String> get() = shown.keys
}

/** How many views count each key; a key is in while one does. */
internal class ViewCounts {
    private val counts = ConcurrentHashMap<String, Int>()
    /** True when it is the key's first view. */
    fun add(key: String): Boolean = counts.merge(key, 1, Int::plus) == 1
    /** True once no view is left. */
    fun remove(key: String): Boolean = counts.compute(key) { _, n -> ((n ?: 1) - 1).takeIf { it > 0 } } == null
    val keys: Set<String> get() = counts.keys
}

