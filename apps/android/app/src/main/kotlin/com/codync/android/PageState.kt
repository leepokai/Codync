package com.codync.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember

/** The computer without any chat's or thread's rows, and without its call, which draws itself ([LocalCall]): what a list of bots is drawn from. */
internal fun AppState.withoutRows() = copy(entries = emptyList(), threadEntries = emptyMap(), mirrorRevision = 0, voice = null)

/** What a chat's row is drawn from besides its own entry: neither the other rows nor what is being typed. */
internal fun AppState.aroundRows() = withoutRows().copy(drafts = emptyMap())

/** The computer with the rows of [bot]'s chat alone: what its page is drawn from. */
internal fun AppState.chatPage(bot: String) = withoutRows().copy(entries = entries.filter { it.botId == bot })

/**
 * [value], as the same object until another one comes that differs. Every event of any bot gives the app a whole new
 * [AppState], and Compose draws again whatever is handed another object: a page handed [chatPage] through this one is
 * drawn again only for what it shows.
 */
@Composable internal fun <T> rememberUnchanged(value: T): T = remember(value) { value }
