package com.codync.android

/** Release builds have no history-paging test hook. Debug and releaseAcceptance supply the seam. */
@Suppress("UNUSED_PARAMETER") // The debug seam takes the bot id; release ignores it.
internal suspend fun AppStore.runBeforeHistoryCommit(botId: String) = Unit
