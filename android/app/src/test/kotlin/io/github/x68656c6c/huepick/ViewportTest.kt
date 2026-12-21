package io.github.x68656c6c.huepick

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ViewportTest {
    private fun portrait() = Viewport(4000, 3000).apply { resize(1080, 2340) }

    @Test
    fun aPictureFirstFitsTheViewAndSitsInItsMiddle() {
        val v = portrait()
        assertEquals(0.27f, v.scale, 1e-6f)
        assertEquals(0f, v.offsetX, 1e-3f)
        assertEquals((2340 - 3000 * 0.27f) / 2, v.offsetY, 1e-2f)
    }

    @Test
    fun screenAndPictureMapBackAndForth() {
        val v = portrait()
        v.zoom(5f, 400f, 900f)
        v.pan(-37f, 12f)
        val (sx, sy) = v.toScreen(1234.5f, 987.25f)
        val (px, py) = v.toPicture(sx, sy)
        assertEquals(1234.5f, px, 1e-2f)
        assertEquals(987.25f, py, 1e-2f)
    }

    @Test
    fun zoomingKeepsWhatIsUnderTheFingers() {
        val v = portrait()
        val before = v.toPicture(600f, 1200f)
        // far enough in that neither edge of the picture is in view to hold it back
        v.zoom(10f, 600f, 1200f)
        val after = v.toPicture(600f, 1200f)
        assertEquals(before.first, after.first, 1e-2f)
        assertEquals(before.second, after.second, 1e-2f)
    }

    @Test
    fun theZoomStopsAtFitAndAtTheClosest() {
        val v = portrait()
        v.zoom(0.01f, 540f, 1170f)
        assertEquals(v.fit, v.scale, 1e-6f)
        v.zoom(1e6f, 540f, 1170f)
        assertEquals(Viewport.MAX_SCALE, v.scale, 1e-6f)
        v.zoom(Float.NaN, 0f, 0f)
        v.zoom(-1f, 0f, 0f)
        assertEquals(Viewport.MAX_SCALE, v.scale, 1e-6f)
    }

    @Test
    fun aZoomedPictureCanBePulledInFromTheScreensEdgesButNotAway() {
        val v = portrait()
        v.zoom(10f, 540f, 1170f)
        v.pan(1e6f, 1e6f)
        // its top left comes three tenths of the view in, clear of the back gesture and the bars
        assertEquals(0.3f * 1080, v.offsetX, 1e-1f)
        assertEquals(0.3f * 2340, v.offsetY, 1e-1f)
        v.pan(-1e7f, -1e7f)
        assertEquals(1080 - 4000 * v.scale - 0.3f * 1080, v.offsetX, 1e-1f)
        assertEquals(2340 - 3000 * v.scale - 0.3f * 2340, v.offsetY, 1e-1f)
    }

    @Test
    fun aTinyPictureCanStillBeEnlarged() {
        val v = Viewport(4, 4).apply { resize(1080, 2340) }
        assertEquals(270f, v.scale, 1e-3f)
        v.zoom(0.5f, 540f, 1170f)
        assertEquals(270f, v.scale, 1e-3f)
    }

    @Test
    fun turningTheScreenKeepsAFittedPictureFitted() {
        val v = portrait()
        v.resize(2340, 1080)
        assertEquals(0.36f, v.scale, 1e-6f)
        val (sx, _) = v.toScreen(2000f, 1500f)
        assertEquals(1170f, sx, 1e-1f)
    }

    @Test
    fun turningTheScreenKeepsWhatIsInTheMiddle() {
        val v = portrait()
        v.zoom(20f, 300f, 700f)
        val (cx, cy) = v.toPicture(540f, 1170f)
        v.resize(2340, 1080)
        val (nx, ny) = v.toPicture(1170f, 540f)
        assertTrue(kotlin.math.abs(cx - nx) < 0.5f && kotlin.math.abs(cy - ny) < 0.5f)
    }
}
