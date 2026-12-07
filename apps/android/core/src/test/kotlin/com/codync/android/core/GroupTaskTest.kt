package com.codync.android.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class GroupTaskTest {
    private val line = GroupTask("a", "t1", "Ship", GroupTaskStatus.Done)

    @Test fun aTasksLineOpensItsThreadElseTheMembersChatAndNothingWithoutTheMember() {
        assertEquals(GroupTaskTarget.Thread, line.target(listOf(WorkTask("t1", status = WorkStatus.Done))))
        assertEquals(GroupTaskTarget.Chat, line.target(listOf(WorkTask("t2", status = WorkStatus.Done))))
        assertNull(line.target(null))
    }
}
