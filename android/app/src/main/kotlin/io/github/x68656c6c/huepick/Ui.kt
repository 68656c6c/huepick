package io.github.x68656c6c.huepick

import android.content.Context
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.content.res.ColorStateList
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.TextView

/** The core's theme, as Android colours. */
class Palette(c: IntArray) {
    val background = opaque(c[0])
    val surface = opaque(c[1])
    val onSurface = opaque(c[2])
    val onSurfaceVariant = opaque(c[3])
    val primary = opaque(c[4])
    val onPrimary = opaque(c[5])
    val outline = opaque(c[6])

    companion object {
        fun opaque(rgb: Int) = rgb or 0xff000000.toInt()

        /** The core's own dark colours, should the core not answer. */
        val FALLBACK = intArrayOf(0x141218, 0x211f26, 0xe6e0e9, 0xcac4d0, 0xd0bcff, 0x381e72, 0x49454f)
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

/** A button in the card's manner: text in a pill, at least a finger tall. */
fun Context.pill(text: String, p: Palette, filled: Boolean = false): TextView = TextView(this).apply {
    this.text = text
    setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
    typeface = Typeface.DEFAULT_BOLD
    gravity = Gravity.CENTER
    maxLines = 1
    setTextColor(if (filled) p.onPrimary else p.onSurface)
    setPadding(dpi(16f), 0, dpi(16f), 0)
    minHeight = dpi(48f)
    minWidth = dpi(48f)
    val shape = if (filled) box(p.primary, 24f) else box(p.surface, 24f, p.outline)
    background = RippleDrawable(ColorStateList.valueOf(p.primary and 0x40ffffff), shape, box(-1, 24f))
    isClickable = true
    isFocusable = true
}

fun Context.label(text: String, size: Float, colour: Int, bold: Boolean = false): TextView = TextView(this).apply {
    this.text = text
    setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
    setTextColor(colour)
    if (bold) typeface = Typeface.DEFAULT_BOLD
}

fun View.show(yes: Boolean) {
    visibility = if (yes) View.VISIBLE else View.GONE
}
