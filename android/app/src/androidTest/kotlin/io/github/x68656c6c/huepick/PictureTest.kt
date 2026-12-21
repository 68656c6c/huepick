package io.github.x68656c6c.huepick

import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.ColorSpace
import android.media.ExifInterface
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith

/** Pictures of the awkward kinds, opened on a device as the app opens them. */
@RunWith(AndroidJUnit4::class)
class PictureTest {
    private val dir = InstrumentationRegistry.getInstrumentation().targetContext.cacheDir

    private fun file(name: String, b: Bitmap, format: Bitmap.CompressFormat) = File(dir, name).also { f ->
        f.outputStream().use { b.compress(format, 100, it) }
    }

    @Test
    fun aPictureLongerThanTheCapComesDownToIt() {
        val wide = Bitmap.createBitmap(8192, 64, Bitmap.Config.ARGB_8888).apply { eraseColor(Color.rgb(10, 200, 30)) }
        val b = Picture.open(file("wide.png", wide, Bitmap.CompressFormat.PNG))!!
        assertEquals(4096 to 32, b.width to b.height)
        assertEquals(Color.rgb(10, 200, 30), b.getPixel(2000, 16))
    }

    @Test
    fun aPhotoTakenSidewaysIsOpenedUpright() {
        val land = Bitmap.createBitmap(200, 100, Bitmap.Config.ARGB_8888).apply { eraseColor(Color.GRAY) }
        val f = file("turned.jpg", land, Bitmap.CompressFormat.JPEG)
        ExifInterface(f.path).apply {
            setAttribute(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_ROTATE_90.toString())
            saveAttributes()
        }
        val b = Picture.open(f)!!
        assertEquals(100 to 200, b.width to b.height)
    }

    @Test
    fun whatIsSeeThroughIsReadAsOnWhite() {
        val src = Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888)
        src.setPixel(1, 1, Color.argb(255, 20, 40, 60))
        src.setPixel(2, 2, Color.argb(128, 0, 0, 0))
        val b = Picture.open(file("clear.png", src, Bitmap.CompressFormat.PNG))!!
        assertEquals(Bitmap.Config.ARGB_8888, b.config)
        assertEquals(Color.WHITE, b.getPixel(0, 0))
        assertEquals(Color.rgb(20, 40, 60), b.getPixel(1, 1))
        // half black over white is a mid grey
        val half = b.getPixel(2, 2)
        assertEquals(255, Color.alpha(half))
        assertEquals(127f, Color.red(half).toFloat(), 2f)
        assertFalse("the core reads the pixels in place, which a picture that can change would make it copy to the screen again each frame", b.isMutable)
    }

    @Test
    fun aWideGamutPictureIsBroughtToSrgb() {
        val p3 = Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888, true, ColorSpace.get(ColorSpace.Named.DISPLAY_P3))
        // the reddest red the wider space has, which sRGB cannot show
        p3.eraseColor(Color.pack(1f, 0f, 0f, 1f, ColorSpace.get(ColorSpace.Named.DISPLAY_P3)))
        val b = Picture.open(file("p3.png", p3, Bitmap.CompressFormat.PNG))!!
        assertEquals(ColorSpace.get(ColorSpace.Named.SRGB), b.colorSpace)
        assertEquals(Color.rgb(255, 0, 0), b.getPixel(1, 1))
    }

    @Test
    fun whatIsNoPictureIsNotOpened() {
        val f = File(dir, "notes.txt").apply { writeText("not a picture") }
        assertNull(Picture.open(f))
        assertNull(Picture.open(File(dir, "there-is-no-such-file")))
    }

    @Test
    fun anOrdinaryPictureOpensAsItIs() {
        val src = Bitmap.createBitmap(30, 20, Bitmap.Config.ARGB_8888).apply { eraseColor(Color.rgb(58, 123, 213)) }
        val b = Picture.open(file("plain.png", src, Bitmap.CompressFormat.PNG))
        assertNotNull(b)
        assertEquals(30 to 20, b!!.width to b.height)
        assertEquals(Color.rgb(58, 123, 213), b.getPixel(15, 10))
    }
}
