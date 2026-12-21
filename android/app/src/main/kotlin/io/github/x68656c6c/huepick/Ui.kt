package io.github.x68656c6c.huepick

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.graphics.fonts.Font
import android.graphics.fonts.FontFamily
import android.os.Build
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.TextView
import java.nio.ByteBuffer

/** The core's theme, as Android colours. */
class Palette(c: IntArray) {
    val background = opaque(c[0])
    val surface = opaque(c[1])
    val onSurface = opaque(c[2])
    val onSurfaceVariant = opaque(c[3])
    val primary = opaque(c[4])
    val onPrimary = opaque(c[5])
    val outline = opaque(c[6])

    /** The card's tint behind what is chosen: a sixth of `primary` over `surface`. */
    val tint = mix(primary, surface, 0.16f)

    companion object {
        fun opaque(rgb: Int) = rgb or 0xff000000.toInt()

        fun mix(over: Int, under: Int, share: Float): Int = opaque(
            listOf(16, 8, 0).fold(0) { sum, s ->
                val (o, u) = (over shr s and 0xff) to (under shr s and 0xff)
                sum or ((u + (o - u) * share).toInt() shl s)
            },
        )

        /** The core's own dark colours, should the core not answer. */
        val FALLBACK = intArrayOf(0x141218, 0x211f26, 0xe6e0e9, 0xcac4d0, 0xd0bcff, 0x381e72, 0x49454f)

        /**
         * The colours the phone made from its wallpaper, in the core's order,
         * as the desktop takes noctalia's or Windows' accent. Null before
         * Android 12, which makes none.
         */
        fun phone(context: Context, dark: Boolean): IntArray? {
            if (Build.VERSION.SDK_INT < 31) return null
            val ids = if (dark) {
                intArrayOf(
                    android.R.color.system_neutral1_900, android.R.color.system_neutral1_800,
                    android.R.color.system_neutral1_100, android.R.color.system_neutral2_200,
                    android.R.color.system_accent1_200, android.R.color.system_accent1_800,
                    android.R.color.system_neutral2_700,
                )
            } else {
                intArrayOf(
                    android.R.color.system_neutral1_10, android.R.color.system_neutral1_50,
                    android.R.color.system_neutral1_900, android.R.color.system_neutral2_700,
                    android.R.color.system_accent1_600, android.R.color.system_accent1_0,
                    android.R.color.system_neutral2_200,
                )
            }
            return IntArray(ids.size) { context.getColor(ids[it]) and 0xffffff }
        }
    }
}

/** The card's font, for the app's own text. The core carries the file; the system's font stands in if it cannot be read. */
object Type {
    val regular: Typeface by lazy { made(400) ?: Typeface.DEFAULT }
    val bold: Typeface by lazy { made(650) ?: Typeface.DEFAULT_BOLD }

    private fun made(weight: Int): Typeface? = try {
        val file: ByteBuffer? = Native.font()
        file?.let {
            val font = Font.Builder(it).setFontVariationSettings("'wght' $weight").setWeight(weight).build()
            Typeface.CustomFallbackBuilder(FontFamily.Builder(font).build()).setSystemFallback("sans-serif").build()
        }
    } catch (_: java.io.IOException) {
        null
    }
}

fun Context.dp(v: Float): Float = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v, resources.displayMetrics)

fun Context.dpi(v: Float): Int = dp(v).toInt()

/** A rounded box: `fill`, with a hairline of `stroke` when given. */
fun Context.box(fill: Int, radius: Float, stroke: Int? = null): GradientDrawable = GradientDrawable().apply {
    setColor(fill)
    cornerRadius = dp(radius)
    if (stroke != null) setStroke(dpi(1f).coerceAtLeast(1), stroke)
}

/** A swatch of `rgb` with an edge, so that a dark colour on a dark panel still shows. */
fun Context.swatch(rgb: Int, p: Palette, radius: Float = 8f): GradientDrawable = box(Palette.opaque(rgb), radius, p.outline)

/** What a button looks like says what it is: at most one on a screen is `MAIN`. */
enum class Look {
    /** Any button. */
    PLAIN,

    /** The one thing to do next. */
    MAIN,

    /** A choice that is switched on, tinted as the card tints what is chosen. */
    ON,
}

/** A button: text in a pill, at least a finger tall. */
fun Context.pill(text: String, p: Palette, look: Look = Look.PLAIN): TextView = label(text, 14f, p.onSurface, bold = true).apply {
    gravity = Gravity.CENTER
    maxLines = 1
    setPadding(dpi(16f), 0, dpi(16f), 0)
    minHeight = dpi(48f)
    minWidth = dpi(48f)
    dress(p, look)
    isClickable = true
    isFocusable = true
}

fun TextView.dress(p: Palette, look: Look) {
    if (tag == look) return
    tag = look
    setTextColor(
        when (look) {
            Look.PLAIN -> p.onSurface
            Look.MAIN -> p.onPrimary
            Look.ON -> p.primary
        },
    )
    val shape = when (look) {
        Look.PLAIN -> context.box(p.surface, 24f, p.outline)
        Look.MAIN -> context.box(p.primary, 24f)
        Look.ON -> context.box(p.tint, 24f, p.primary)
    }
    background = RippleDrawable(ColorStateList.valueOf(p.primary and 0x40ffffff), shape, context.box(-1, 24f))
}

fun Context.label(text: String, size: Float, colour: Int, bold: Boolean = false): TextView = TextView(this).apply {
    this.text = text
    setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
    setTextColor(colour)
    typeface = if (bold) Type.bold else Type.regular
}

fun View.show(yes: Boolean) {
    visibility = if (yes) View.VISIBLE else View.GONE
}
