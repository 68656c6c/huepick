package io.github.x68656c6c.huepick

import org.junit.Assert.assertEquals
import org.junit.Test

class GestureTest {
    private val g = Gesture(slop = 10f)

    @Test
    fun aFingerAimsWhileItSlidesAndPicksWhereItLifts() {
        g.down(Tool.FINGER, 100f, 100f)
        assertEquals(Aim.Point(100f, 100f), g.aim)
        g.move(300f, 250f)
        assertEquals(Aim.Point(300f, 250f), g.aim)
        assertEquals(Aim.Point(300f, 250f), g.up())
        assertEquals(Aim.None, g.aim)
    }

    @Test
    fun aFingerInAreaModeMarksAnArea() {
        g.areaMode = true
        g.down(Tool.FINGER, 100f, 100f)
        g.move(300f, 250f)
        assertEquals(Aim.Area(100f, 100f, 300f, 250f), g.aim)
        assertEquals(Aim.Area(100f, 100f, 300f, 250f), g.up())
    }

    @Test
    fun aTouchThatNeverLeavesTheSlopPicksThePointItBeganAt() {
        g.areaMode = true
        g.down(Tool.FINGER, 100f, 100f)
        g.move(106f, 95f)
        assertEquals(Aim.Point(100f, 100f), g.up())
    }

    @Test
    fun aDragThatComesBackIsStillAnArea() {
        g.down(Tool.PEN, 100f, 100f)
        g.move(200f, 200f)
        g.move(103f, 102f)
        assertEquals(Aim.Area(100f, 100f, 103f, 102f), g.up())
    }

    @Test
    fun aPenHoveringAimsAndPicksNothing() {
        g.hover(50f, 60f)
        assertEquals(Aim.Point(50f, 60f), g.aim)
        g.hoverExit()
        assertEquals(Aim.None, g.aim)
        assertEquals(Aim.None, g.up())
    }

    @Test
    fun aPenTapPicksThePointOfTheTouch() {
        g.hover(50f, 60f)
        g.down(Tool.PEN, 52f, 61f)
        g.move(55f, 63f)
        assertEquals(Aim.Point(52f, 61f), g.up())
    }

    @Test
    fun aPenDragMarksAnAreaWithoutAreaMode() {
        g.down(Tool.PEN, 10f, 10f)
        g.move(90f, 40f)
        assertEquals(Aim.Area(10f, 10f, 90f, 40f), g.up())
    }

    @Test
    fun aCancelledDragPicksNothing() {
        g.down(Tool.FINGER, 100f, 100f)
        g.move(150f, 150f)
        g.cancel()
        assertEquals(Aim.None, g.aim)
        g.move(200f, 200f)
        assertEquals(Aim.None, g.aim)
        assertEquals(Aim.None, g.up())
    }

    @Test
    fun aPressAfterACancelStartsAfresh() {
        g.down(Tool.FINGER, 100f, 100f)
        g.cancel()
        g.up()
        g.down(Tool.FINGER, 20f, 30f)
        assertEquals(Aim.Point(20f, 30f), g.up())
    }

    @Test
    fun aHoverDuringAPressChangesNothing() {
        g.down(Tool.PEN, 10f, 10f)
        g.hover(500f, 500f)
        g.hoverExit()
        assertEquals(Aim.Point(10f, 10f), g.up())
    }
}
