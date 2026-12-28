package com.codync.android

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** iOS `theListShowsUnderTheComposerOnlyWhenScrolledAway`: the list stops at the composer only while it rests at the end. */
class FollowTest {
    @Test fun `the list shows under the composer only when scrolled away`() {
        val follow = Follow()
        assertTrue(follow.atEnd)

        follow.touched = true
        assertFalse(follow.atEnd)
        follow.touched = false
        follow.following = false
        assertFalse(follow.atEnd)

        follow.jumpBack()
        assertTrue(follow.following)
        assertFalse(follow.atEnd)
        // A new message's glide taking over on the way down is not the end yet.
        assertFalse(follow.landed(atBottom = false))
        assertTrue(follow.landed(atBottom = true))
        follow.land()
        assertTrue(follow.atEnd)
    }

    @Test fun `the reader taking over a jump ends it`() {
        val follow = Follow()
        follow.following = false
        follow.jumpBack()
        follow.touched = true
        assertTrue(follow.landed(atBottom = false))
    }
}
