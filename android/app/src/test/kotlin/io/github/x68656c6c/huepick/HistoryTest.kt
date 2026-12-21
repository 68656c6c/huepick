package io.github.x68656c6c.huepick

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class HistoryTest {
    @get:Rule
    val dir = TemporaryFolder()

    private fun file() = File(dir.root, "sub/history")

    @Test
    fun picksComeBackNewestFirstFromTheFile() {
        val h = History(file())
        h.add(Pick(0x112233, 1000, false))
        h.add(Pick(0xaabbcc, 2000, true))
        val again = History(file())
        assertEquals(listOf(Pick(0xaabbcc, 2000, true), Pick(0x112233, 1000, false)), again.all())
    }

    @Test
    fun onePickCanBeTakenOut() {
        val h = History(file())
        h.add(Pick(1, 1000, false))
        h.add(Pick(2, 2000, false))
        h.remove(Pick(1, 1000, false))
        assertEquals(listOf(Pick(2, 2000, false)), History(file()).all())
    }

    @Test
    fun clearingLeavesNone() {
        val h = History(file())
        h.add(Pick(1, 1000, false))
        h.clear()
        assertTrue(History(file()).all().isEmpty())
    }

    @Test
    fun aBrokenLineLosesOnlyItself() {
        file().parentFile!!.mkdirs()
        file().writeText("2000 aabbcc a\nnot a line\n1000 11223 p\n\n500 0000ff p\n9 zzzzzz p\n8 00ff00 x\n")
        assertEquals(listOf(Pick(0xaabbcc, 2000, true), Pick(0x0000ff, 500, false)), History(file()).all())
    }

    @Test
    fun aColourWithAlphaOnTopIsKeptWithoutIt() {
        val h = History(file())
        h.add(Pick(0xff12abff.toInt(), 1, false))
        assertEquals(0x12abff, History(file()).all()[0].rgb)
    }

    @Test
    fun theListStopsGrowing() {
        val h = History(file())
        repeat(History.MAX + 20) { h.add(Pick(it, it.toLong(), false)) }
        assertEquals(History.MAX, History(file()).all().size)
        assertEquals(History.MAX + 19, h.all()[0].rgb)
    }

    @Test
    fun noFileIsAnEmptyHistory() {
        assertTrue(History(File(dir.root, "nothing/here")).all().isEmpty())
    }
}
