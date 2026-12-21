package com.codync.android

import com.codync.android.core.Bot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class NoticeOwnerTest {
    @Test fun `a thread opens its parent settings and a group opens only a known member`() {
        val parent = Bot("parent")
        val group = Bot("group", kind = "group")
        val bots = listOf(parent, group)
        assertEquals(parent, noticeOwner(bots, "thread", parent))
        assertEquals(parent, noticeOwner(bots, parent.id, group))
        assertNull(noticeOwner(bots, "gone", group))
    }
}
