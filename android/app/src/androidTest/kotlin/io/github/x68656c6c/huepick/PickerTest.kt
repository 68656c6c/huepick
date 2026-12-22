package io.github.x68656c6c.huepick

import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.net.Uri
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import kotlin.math.abs
import kotlin.math.min
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The app as it runs: a picture of four plain quarters is shared to it, and
 * fingers and a pen are put on the screen as the system would report them.
 */
@RunWith(AndroidJUnit4::class)
class PickerTest {
    private val inst = InstrumentationRegistry.getInstrumentation()
    private val context: Context = inst.targetContext
    private val historyFile = File(context.filesDir, "history")
    private lateinit var scenario: ActivityScenario<MainActivity>

    private val blue = 0x3a7bd5
    private val red = 0xe94f37

    @Before
    fun start() {
        historyFile.delete()
        File(context.filesDir, "current").delete()
        context.getSharedPreferences("huepick", Context.MODE_PRIVATE).edit().clear().commit()
        scenario = ActivityScenario.launch(share(quarters()))
        waitFor("the picture to open") { on { it.picker.hasPicture } }
    }

    @After
    fun stop() {
        scenario.close()
    }

    /** 400 by 400: blue top left, red top right, green and yellow below. */
    private fun quarters(): File {
        val b = Bitmap.createBitmap(400, 400, Bitmap.Config.ARGB_8888)
        val c = Canvas(b)
        val p = Paint()
        for ((i, rgb) in listOf(blue, red, 0x44af69, 0xf6ae2d).withIndex()) {
            p.color = rgb or 0xff000000.toInt()
            val (x, y) = (i % 2) * 200f to (i / 2) * 200f
            c.drawRect(x, y, x + 200f, y + 200f, p)
        }
        return File(context.cacheDir, "quarters.png").also { f -> f.outputStream().use { b.compress(Bitmap.CompressFormat.PNG, 100, it) } }
    }

    private fun share(f: File) = Intent(context, MainActivity::class.java)
        .setAction(Intent.ACTION_SEND)
        .setType("image/png")
        .putExtra(Intent.EXTRA_STREAM, Uri.fromFile(f))

    private fun <T> on(f: (MainActivity) -> T): T {
        var r: T? = null
        scenario.onActivity { r = f(it) }
        @Suppress("UNCHECKED_CAST")
        return r as T
    }

    private fun waitFor(what: String, done: () -> Boolean) {
        val end = SystemClock.uptimeMillis() + 10_000
        while (!done()) {
            assertTrue("waited too long for $what", SystemClock.uptimeMillis() < end)
            SystemClock.sleep(50)
        }
    }

    /** Where a pixel of the 400 by 400 picture is on the screen while it is fitted. */
    private fun at(px: Float, py: Float): Pair<Float, Float> = on {
        val (w, h) = it.picker.width to it.picker.height
        val s = min(w / 400f, h / 400f)
        (w - 400 * s) / 2 + px * s to (h - 400 * s) / 2 + py * s
    }

    private fun event(action: Int, tool: Int, points: List<Pair<Float, Float>>, down: Long, buttons: Int = 0): MotionEvent {
        val props = points.indices.map { i -> MotionEvent.PointerProperties().apply { id = i; toolType = tool } }.toTypedArray()
        val coords = points.map { (x, y) -> MotionEvent.PointerCoords().apply { this.x = x; this.y = y; pressure = 1f; size = 1f } }.toTypedArray()
        val source = if (tool == MotionEvent.TOOL_TYPE_STYLUS) InputDevice.SOURCE_STYLUS else InputDevice.SOURCE_TOUCHSCREEN
        return MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, points.size, props, coords, 0, buttons, 1f, 1f, 0, 0, source, 0)
    }

    private fun touch(action: Int, tool: Int, down: Long, vararg points: Pair<Float, Float>, buttons: Int = 0) = on {
        val e = event(action, tool, points.toList(), down, buttons)
        it.picker.dispatchTouchEvent(e)
        e.recycle()
    }

    private fun hover(action: Int, point: Pair<Float, Float>) = on {
        val e = event(action, MotionEvent.TOOL_TYPE_STYLUS, listOf(point), SystemClock.uptimeMillis())
        it.picker.dispatchGenericMotionEvent(e)
        e.recycle()
    }

    private fun drag(tool: Int, from: Pair<Float, Float>, to: Pair<Float, Float>) {
        val down = SystemClock.uptimeMillis()
        touch(MotionEvent.ACTION_DOWN, tool, down, from)
        for (k in 1..8) {
            touch(MotionEvent.ACTION_MOVE, tool, down, from.first + (to.first - from.first) * k / 8 to from.second + (to.second - from.second) * k / 8)
        }
        touch(MotionEvent.ACTION_UP, tool, down, to)
    }

    private fun tap(tool: Int, point: Pair<Float, Float>) {
        val down = SystemClock.uptimeMillis()
        touch(MotionEvent.ACTION_DOWN, tool, down, point)
        touch(MotionEvent.ACTION_UP, tool, down, point)
    }

    /** Presses "Copy", which is what copies a pick and keeps it. */
    private fun copy() = on { it.copyButton.performClick() }

    /** What the history holds once "Copy" was pressed for what is picked, if anything is. */
    private fun picks(): List<Pick> {
        copy()
        return History(historyFile).all()
    }

    private fun clipboard(): String = on {
        it.getSystemService(ClipboardManager::class.java).primaryClip?.getItemAt(0)?.text?.toString() ?: ""
    }

    private val finger = MotionEvent.TOOL_TYPE_FINGER
    private val pen = MotionEvent.TOOL_TYPE_STYLUS

    @Test
    fun aTapPicksThePixelUnderIt() {
        tap(finger, at(100f, 100f))
        assertEquals(listOf(blue to false), picks().map { it.rgb to it.area })
        assertEquals("#3A7BD5", clipboard())
        assertTrue(on { it.picker.hasCard })
    }

    @Test
    fun aFingerPicksWhereItLiftsNotWhereItLanded() {
        drag(finger, at(100f, 100f), at(300f, 100f))
        assertEquals(listOf(red to false), picks().map { it.rgb to it.area })
        assertEquals("#E94F37", clipboard())
    }

    @Test
    fun theChosenFormatIsWhatIsCopied() {
        // the chip is what a person taps; it steps hex to rgb
        on { a -> a.findViewById<android.view.View>(android.R.id.content).let { root -> pressText(root, "hex") } }
        tap(finger, at(100f, 100f))
        copy()
        assertEquals("rgb(58, 123, 213)", clipboard())
    }

    private fun pressText(v: android.view.View, text: String): Boolean {
        if (v is android.widget.TextView && v.text.toString() == text) return v.performClick()
        if (v is android.view.ViewGroup) for (i in 0 until v.childCount) if (pressText(v.getChildAt(i), text)) return true
        return false
    }

    @Test
    fun aDragInAreaModeGivesTheAverageOfWhatItCrosses() {
        on { it.picker.areaMode = true }
        // from 50 left of the middle to 49 right of it: as much blue as red
        drag(finger, at(150.5f, 100.5f), at(249.5f, 100.5f))
        val p = picks().single()
        assertTrue(p.area)
        for (shift in listOf(16, 8, 0)) {
            val want = ((blue shr shift and 0xff) + (red shr shift and 0xff)) / 2
            assertTrue("channel at $shift: ${p.rgb.toString(16)}", abs((p.rgb shr shift and 0xff) - want) <= 1)
        }
    }

    @Test
    fun aPenHoveringPicksNothingAndATapOfItPicks() {
        hover(MotionEvent.ACTION_HOVER_ENTER, at(100f, 100f))
        hover(MotionEvent.ACTION_HOVER_MOVE, at(120f, 110f))
        assertTrue(picks().isEmpty())
        assertFalse(on { it.picker.hasCard })
        hover(MotionEvent.ACTION_HOVER_EXIT, at(120f, 110f))
        tap(pen, at(300f, 100f))
        assertEquals(listOf(red to false), picks().map { it.rgb to it.area })
    }

    @Test
    fun aPenDragMarksAnAreaWithoutAreaMode() {
        drag(pen, at(20.5f, 20.5f), at(119.5f, 119.5f))
        assertEquals(listOf(blue to true), picks().map { it.rgb to it.area })
    }

    @Test
    fun thePenButtonCallsADragOff() {
        val down = SystemClock.uptimeMillis()
        val (from, to) = at(20f, 20f) to at(120f, 120f)
        touch(MotionEvent.ACTION_DOWN, pen, down, from)
        touch(MotionEvent.ACTION_MOVE, pen, down, to, buttons = MotionEvent.BUTTON_STYLUS_PRIMARY)
        touch(MotionEvent.ACTION_UP, pen, down, to)
        assertTrue(picks().isEmpty())
    }

    @Test
    fun twoFingersMoveThePictureAndPickNothing() {
        val down = SystemClock.uptimeMillis()
        val (a, b) = at(100f, 200f) to at(300f, 200f)
        val fitted = on { it.picker.scale }
        touch(MotionEvent.ACTION_DOWN, finger, down, a)
        touch(MotionEvent.ACTION_POINTER_DOWN or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT), finger, down, a, b)
        touch(MotionEvent.ACTION_MOVE, finger, down, a.first - 150 to a.second, b.first + 150 to b.second)
        touch(MotionEvent.ACTION_POINTER_UP or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT), finger, down, a.first - 150 to a.second, b.first + 150 to b.second)
        touch(MotionEvent.ACTION_UP, finger, down, a.first - 150 to a.second)
        assertTrue(picks().isEmpty())
        // the fingers began 200 of the picture's pixels apart and ended 300 screen pixels further
        val now = on { it.picker.scale }
        val want = fitted * (200 * fitted + 300) / (200 * fitted)
        assertEquals(want, now, want * 0.02f)
    }

    @Test
    fun aTouchBesideThePicturePicksNothing() {
        // a square picture on a tall screen leaves bands above and below it
        val (x, y) = at(200f, 0f)
        tap(finger, x to y / 2)
        assertTrue(picks().isEmpty())
    }

    @Test
    fun anAreaDraggedWhollyBesideThePicturePicksNothing() {
        val (x, y) = at(200f, 0f)
        drag(pen, x - 200 to y / 4, x + 200 to y / 2)
        assertTrue(picks().isEmpty())
    }

    @Test
    fun anAreaThatReachesOffThePictureIsCutToIt() {
        // from above the picture down into the blue quarter
        val (x, y) = at(100f, 0f)
        drag(pen, x - 50 to y / 2, at(150f, 100f))
        assertEquals(listOf(blue to true), picks().map { it.rgb to it.area })
    }

    @Test
    fun aPenStillHoveringWhereItPickedLeavesTheCardOnThePick() {
        // the last blue pixel before the red quarter
        val (x, y) = at(199.5f, 100f)
        tap(pen, x to y)
        assertEquals(blue, on { it.picker.shownRgb })
        // lifting a pen is at once a hover, a hair away: here that hair is over the red
        hover(MotionEvent.ACTION_HOVER_ENTER, x + 4 to y)
        assertEquals(blue, on { it.picker.shownRgb })
        // once it moves on, the card follows it again
        hover(MotionEvent.ACTION_HOVER_MOVE, at(300f, 100f))
        assertEquals(red, on { it.picker.shownRgb })
        hover(MotionEvent.ACTION_HOVER_EXIT, at(300f, 100f))
        assertEquals(blue, on { it.picker.shownRgb })
    }

    @Test
    fun pickingAloneCopiesNothingAndKeepsNothing() {
        on { it.getSystemService(ClipboardManager::class.java).setPrimaryClip(android.content.ClipData.newPlainText("", "nothing yet")) }
        val before = clipboard()
        tap(finger, at(100f, 100f))
        assertEquals(blue, on { it.picker.pick?.first })
        assertTrue(History(historyFile).all().isEmpty())
        assertEquals(before, clipboard())
        // "Copy" does both, and a second press does not keep it twice
        copy()
        copy()
        assertEquals(listOf(blue), History(historyFile).all().map { it.rgb })
        assertEquals("#3A7BD5", clipboard())
    }

    @Test
    fun theCardIsOutOfTheWayWhileADragGoesOn() {
        on { it.picker.cardOpen = true }
        val down = SystemClock.uptimeMillis()
        val (from, to) = at(50f, 50f) to at(150f, 150f)
        touch(MotionEvent.ACTION_DOWN, finger, down, from)
        assertTrue("a finger that only rests shows the card", on { it.picker.cardVisible })
        touch(MotionEvent.ACTION_MOVE, finger, down, to)
        assertFalse(on { it.picker.cardVisible })
        assertTrue("the strip stands in for it", stripShown())
        touch(MotionEvent.ACTION_UP, finger, down, to)
        assertTrue(on { it.picker.cardVisible })
        assertFalse(stripShown())
    }

    private fun stripShown() = on { it.strip.visibility == android.view.View.VISIBLE }

    @Test
    fun aPickBringsUpTheStripAndTheCardOnlyWhenAsked() {
        val down = SystemClock.uptimeMillis()
        touch(MotionEvent.ACTION_DOWN, finger, down, at(100f, 100f))
        assertFalse("no card under a finger that has just landed", on { it.picker.cardVisible })
        touch(MotionEvent.ACTION_UP, finger, down, at(100f, 100f))
        assertFalse(on { it.picker.cardVisible })
        assertTrue(stripShown())
        assertTrue(on { it.strip.contentDescription.toString() }.startsWith("Soothing Sapphire, blue, #3A7BD5"))

        on { it.strip.performClick() }
        assertTrue(on { it.picker.cardVisible })
        assertFalse(stripShown())
        // it was asked for: the next pick leaves it up
        tap(finger, at(300f, 60f))
        assertEquals(red, on { it.picker.shownRgb })
        assertTrue(on { it.picker.cardVisible })
        // back folds it into the strip, and then takes the pick away
        inst.sendKeyDownUpSync(android.view.KeyEvent.KEYCODE_BACK)
        waitFor("the card to fold") { stripShown() }
        assertTrue(on { it.picker.hasCard })
        inst.sendKeyDownUpSync(android.view.KeyEvent.KEYCODE_BACK)
        waitFor("the strip to go") { !stripShown() }
    }

    @Test
    fun theStripFollowsADrag() {
        fun said() = on { it.strip.contentDescription.toString() }
        val down = SystemClock.uptimeMillis()
        touch(MotionEvent.ACTION_DOWN, finger, down, at(100f, 100f))
        // one strip through all of it: nothing on it is made anew
        fun parts() = on { a -> listOf(a.strip.background) + (0 until a.strip.childCount).flatMap { i -> a.strip.getChildAt(i).let { v -> listOf(v, v.background) } } }
        val made = parts()
        for ((x, hex) in listOf(120f to "#3A7BD5", 300f to "#E94F37", 90f to "#3A7BD5")) {
            touch(MotionEvent.ACTION_MOVE, finger, down, at(x, 100f))
            waitFor("the strip to say $hex") { stripShown() && hex in said() }
        }
        touch(MotionEvent.ACTION_UP, finger, down, at(90f, 100f))
        assertTrue(stripShown())
        for ((was, now) in made zip parts()) org.junit.Assert.assertSame(was, now)
        // an area as it grows: from all blue to blue and red
        on { it.picker.areaMode = true }
        touch(MotionEvent.ACTION_DOWN, finger, down, at(100f, 100f))
        touch(MotionEvent.ACTION_MOVE, finger, down, at(150f, 150f))
        waitFor("the area to be blue") { stripShown() && "#3A7BD5" in said() }
        touch(MotionEvent.ACTION_MOVE, finger, down, at(300f, 150f))
        waitFor("the area to be mixed") { "#3A7BD5" !in said() }
        touch(MotionEvent.ACTION_UP, finger, down, at(300f, 150f))
    }

    @Test
    fun theStripKeepsOutOfTheWayOfADrag() {
        val (w, h) = on { it.picker.width.toFloat() to it.picker.height.toFloat() }
        // zoomed in far enough that the picture reaches under the bars
        val down = SystemClock.uptimeMillis()
        val second = MotionEvent.ACTION_POINTER_DOWN or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT)
        touch(MotionEvent.ACTION_DOWN, finger, down, w / 2 - 50 to h / 2)
        touch(second, finger, down, w / 2 - 50 to h / 2, w / 2 + 50 to h / 2)
        touch(MotionEvent.ACTION_MOVE, finger, down, w / 2 - 200 to h / 2, w / 2 + 200 to h / 2)
        touch(MotionEvent.ACTION_UP, finger, down, w / 2 - 200 to h / 2)

        touch(MotionEvent.ACTION_DOWN, finger, down, w / 2 to h / 2)
        for (f in listOf(0.6f, 0.7f, 0.8f, 0.85f, 0.8f, 0.5f, 0.3f, 0.15f, 0.2f)) {
            touch(MotionEvent.ACTION_MOVE, finger, down, w / 2 to h * f)
            inst.waitForIdleSync()
            waitFor("the strip to clear the finger at $f") { on { stripClear(it, h * f) } }
        }
        touch(MotionEvent.ACTION_UP, finger, down, w / 2 to h * 0.2f)
    }

    private fun stripClear(a: MainActivity, y: Float) = a.strip.visibility == android.view.View.VISIBLE && (y < a.strip.top || y > a.strip.bottom)

    @Test
    fun theCardMarksTheFormatThatIsChosen() {
        tap(finger, at(100f, 100f))
        on { it.strip.performClick() }
        fun drawn() = on { a -> a.picker.cardBitmap!!.let { b -> IntArray(b.width * b.height).also { px -> b.getPixels(px, 0, b.width, 0, 0, b.width, b.height) }.toList() } }
        val seen = ArrayList<List<Int>>()
        for (name in listOf("hex", "rgb", "hsl", "oklch")) {
            seen += drawn()
            assertTrue(on { a -> pressText(a.findViewById(android.R.id.content), name) })
        }
        assertEquals("each format is marked in its own way", 4, seen.toSet().size)
        assertEquals("and around again to the first", seen[0], drawn())
    }

    @Test
    fun aTapOnTheCardFoldsItAndPicksNothing() {
        tap(finger, at(100f, 100f))
        on { it.strip.performClick() }
        inst.waitForIdleSync()
        waitFor("the card to be drawn") { on { it.picker.cardMiddle != null } }
        tap(finger, on { it.picker.cardMiddle!! })
        assertFalse(on { it.picker.cardVisible })
        assertTrue(stripShown())
        assertEquals(blue, on { it.picker.pick?.first })
        // a drag that sets out from it picks where it ends
        on { it.strip.performClick() }
        drag(finger, on { it.picker.cardMiddle!! }, at(300f, 60f))
        assertEquals(red, on { it.picker.pick?.first })
    }

    @Test
    fun atMostOneButtonStandsOut() {
        fun main() = on { a ->
            val found = ArrayList<String>()
            fun walk(v: android.view.View) {
                if (v is android.widget.TextView && v.tag == Look.MAIN) found += v.text.toString()
                if (v is android.view.ViewGroup) for (i in 0 until v.childCount) walk(v.getChildAt(i))
            }
            walk(a.findViewById(android.R.id.content))
            found.toList()
        }
        assertEquals(emptyList<String>(), main())
        on { a -> pressText(a.findViewById(android.R.id.content), "area: off") }
        on { it.viewChip.performClick() }
        tap(finger, at(100f, 100f))
        assertEquals(listOf("copy"), main())
    }

    @Test
    fun clearingTheHistoryAsksFirst() {
        tap(finger, at(100f, 100f))
        copy()
        on { it.panel.open() }
        fun press(text: String) = on { it.panel.confirm!!.window!!.decorView.let { v -> pressText(v, text) } }
        on { a -> pressText(a.panel, "clear") }
        assertTrue(press("keep"))
        assertEquals(1, History(historyFile).all().size)
        on { a -> pressText(a.panel, "clear") }
        assertTrue(press("clear"))
        assertTrue(History(historyFile).all().isEmpty())
    }

    @Test
    fun thePhonesOwnColoursAreUsed() {
        val dark = context.resources.configuration.uiMode and android.content.res.Configuration.UI_MODE_NIGHT_MASK == android.content.res.Configuration.UI_MODE_NIGHT_YES
        val own = Palette.phone(context, dark)
        org.junit.Assume.assumeTrue(own != null)
        assertEquals(own!!.toList(), Native.theme(dark)!!.toList())
    }

    @Test
    fun theCoresFontIsReadable() {
        val stands = setOf(android.graphics.Typeface.DEFAULT, android.graphics.Typeface.DEFAULT_BOLD)
        assertFalse(Type.regular in stands || Type.bold in stands)
        val width = { t: android.graphics.Typeface -> Paint().apply { typeface = t; textSize = 100f }.measureText("Soothing Sapphire") }
        assertTrue(width(Type.bold) > width(Type.regular))
    }

    @Test
    fun thePictureIsShownThroughEachKindOfVisionButPickedAsItIs() {
        fun shown() = on { it.picker.shownBitmap!!.getPixel(100, 100) and 0xffffff }
        assertEquals(blue, shown())
        on { it.viewChip.performClick() }
        waitFor("the protan view") { shown() != blue }
        // the desktop's protan for this blue, #4F83D9, to within the step its whole-screen filter works in
        val protan = shown()
        for (shift in listOf(16, 8, 0)) assertEquals((0x4f83d9 shr shift and 0xff).toFloat(), (protan shr shift and 0xff).toFloat(), 1f)
        repeat(3) { on { it.viewChip.performClick() } }
        waitFor("the grey view") { shown().let { c -> c shr 16 == c and 0xff && c shr 8 and 0xff == c and 0xff } }
        // what is picked is the picture's own colour
        tap(finger, at(100f, 100f))
        assertEquals(listOf(blue), picks().map { it.rgb })
        on { it.viewChip.performClick() }
        waitFor("the picture as it is") { shown() == blue }
    }

    @Test
    fun whatIsNoPictureLeavesTheOneThatIsOpen() {
        val notes = File(context.cacheDir, "notes.txt").apply { writeText("not a picture") }
        on { it.startActivity(share(notes)) }
        SystemClock.sleep(1500)
        assertTrue(on { it.picker.hasPicture })
        tap(finger, at(100f, 100f))
        assertEquals(listOf(blue), picks().map { it.rgb })
    }

    @Test
    fun aPickIsInTheHistoryPanelAndStillThereAfterARestart() {
        tap(finger, at(300f, 100f))
        copy()
        on { it.panel.open() }
        assertEquals(1, on { it.panel.list.adapter.count })
        scenario.recreate()
        waitFor("the picture to come back") { on { it.picker.hasPicture } }
        on { it.panel.open() }
        assertEquals(1, on { it.panel.list.adapter.count })
        assertEquals(red, on { (it.panel.list.adapter.getItem(0) as Pick).rgb })
    }

    @Test
    fun backTakesTheCardAway() {
        tap(finger, at(100f, 100f))
        assertTrue(on { it.picker.hasCard })
        inst.sendKeyDownUpSync(android.view.KeyEvent.KEYCODE_BACK)
        waitFor("the card to go") { !on { it.picker.hasCard } }
        assertTrue(on { it.picker.hasPicture })
    }
}
