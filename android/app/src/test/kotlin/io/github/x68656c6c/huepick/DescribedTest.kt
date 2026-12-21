package io.github.x68656c6c.huepick

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DescribedTest {
    private val flat = arrayOf(
        "Soothing Sapphire", "blue",
        "hex", "#3A7BD5", "rgb", "rgb(58, 123, 213)", "hsl", "hsl(215, 65%, 53%)", "oklch", "oklch(0.586 0.153 257.2)",
        "Protan", "#4F83D9", "Blue Jay",
        "Deutan", "#3475D3", "Fading Night",
        "Tritan", "#00909D", "Coral Coast",
        "Greyscale", "#7B7B7B", "Nature Walk",
    )

    @Test
    fun theFlatListIsReadIntoItsParts() {
        val d = Described.parse(flat)!!
        assertEquals("Soothing Sapphire", d.name)
        assertEquals("blue", d.description)
        assertEquals(listOf("hex" to "#3A7BD5", "rgb" to "rgb(58, 123, 213)", "hsl" to "hsl(215, 65%, 53%)", "oklch" to "oklch(0.586 0.153 257.2)"), d.formats)
        assertEquals(4, d.visions.size)
        assertEquals(Described.Vision("Protan", "#4F83D9", "Blue Jay"), d.visions[0])
        assertEquals(Described.Vision("Greyscale", "#7B7B7B", "Nature Walk"), d.visions[3])
    }

    @Test
    fun aListOfAnotherShapeIsNoDescription() {
        assertNull(Described.parse(null))
        assertNull(Described.parse(arrayOf()))
        assertNull(Described.parse(flat.copyOf(flat.size - 1).requireNoNulls()))
    }
}
