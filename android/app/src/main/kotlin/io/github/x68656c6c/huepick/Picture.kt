package io.github.x68656c6c.huepick

import android.content.ContentResolver
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.ColorSpace
import android.graphics.ImageDecoder
import android.graphics.PixelFormat
import android.graphics.PorterDuff
import android.net.Uri
import java.io.File
import kotlin.math.max
import kotlin.math.roundToInt

/**
 * Pictures as the picker needs them: plain 8-bit sRGB in memory that can be
 * read, upright, nothing see-through, and no larger than a phone can hold.
 * A colour picked is then the colour of a pixel of exactly this bitmap.
 */
object Picture {
    /** The longest side kept. A 200-megapixel photo comes down to this; what is picked is a pixel of the smaller picture. */
    const val MAX_SIDE = 4096

    /** More than any photo's file. What is shared is copied before it is looked at, and must not fill the phone. */
    const val MAX_BYTES = 256L * 1024 * 1024

    /** Copies what `uri` points at into `to`. The right to read a shared picture ends with the screen it was shared to, so this is done at once. */
    fun keep(resolver: ContentResolver, uri: Uri, to: File): Boolean = try {
        val input = resolver.openInputStream(uri)
        if (input == null) {
            false
        } else {
            var room = MAX_BYTES
            input.use { src ->
                to.outputStream().use { dst ->
                    val buffer = ByteArray(64 * 1024)
                    while (room >= 0) {
                        val n = src.read(buffer)
                        if (n < 0) break
                        room -= n
                        dst.write(buffer, 0, n)
                    }
                }
            }
            if (room < 0) to.delete()
            room >= 0
        }
    } catch (_: Exception) {
        to.delete()
        false
    }

    /** Null when the file is no picture, cannot be read, or does not fit in memory. */
    fun open(file: File): Bitmap? = try {
        val decoded = ImageDecoder.decodeBitmap(ImageDecoder.createSource(file)) { decoder, info, _ ->
            // memory this app can read, which a picture kept on the GPU is not
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            // wide-gamut and HDR photos are brought to sRGB once, here
            decoder.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB))
            val (w, h) = fitted(info.size.width, info.size.height)
            decoder.setTargetSize(w, h)
            // what is see-through is read as it would look on white
            decoder.setPostProcessor { canvas ->
                canvas.drawColor(Color.WHITE, PorterDuff.Mode.DST_OVER)
                PixelFormat.OPAQUE
            }
        }
        // sixteen bits a channel comes out as another format; the core reads eight
        if (decoded.config == Bitmap.Config.ARGB_8888) decoded else decoded.copy(Bitmap.Config.ARGB_8888, false).also { decoded.recycle() }
    } catch (_: Exception) {
        null
    } catch (_: OutOfMemoryError) {
        null
    }

    /** `w` by `h` brought within `MAX_SIDE`, keeping its shape; never below one pixel. */
    fun fitted(w: Int, h: Int): Pair<Int, Int> {
        val longest = max(w, h)
        if (longest <= MAX_SIDE) return w to h
        val k = MAX_SIDE.toFloat() / longest
        return max(1, (w * k).roundToInt()) to max(1, (h * k).roundToInt())
    }
}
