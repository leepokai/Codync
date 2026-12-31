package com.codync.android

import com.codync.android.core.Computer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ExtensionsPlaceTest {
    private val studio = AppState(Computer("studio", "Studio", "key"))
    private val laptop = AppState(Computer("laptop", "Laptop", "key"))
    private fun account(vararg states: AppState, last: String? = null) = AccountContext(computers = states.map { it.computer }, lastComputerId = last)

    @Test fun thePagesShowTheLastActiveComputerUntilOneIsPicked() {
        val both = listOf(studio, laptop)
        assertEquals(studio, ExtensionsPlace().shown(both, account(studio, laptop)))
        assertEquals(laptop, ExtensionsPlace().shown(both, account(studio, laptop, last = "laptop")))
        assertEquals(studio, ExtensionsPlace(computer = "studio").shown(both, account(studio, laptop, last = "laptop")))
    }

    @Test fun aPickedComputerThatIsGoneLeavesTheLastActiveOne() {
        val picked = ExtensionsPlace(ExtensionsPage.Network, computer = "studio")
        assertEquals(laptop, picked.shown(listOf(laptop), account(laptop)))
        assertNull(picked.shown(emptyList(), account()))
    }
}
