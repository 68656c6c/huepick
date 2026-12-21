package io.github.x68656c6c.huepick

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.drawable.GradientDrawable
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout

/**
 * The colour that is picked, in one line's height: the desktop companion's
 * chip, with a word that says it opens. A pick shows this and not the card,
 * which covers half a phone.
 */
@SuppressLint("ViewConstructor")
class Strip(context: Context, private val palette: Palette) : LinearLayout(context) {
    /** Made once; a drag only changes what is in them. */
    private val colour: GradientDrawable = context.swatch(0, palette)
    private val swatch: View = View(context).apply { background = colour }
    private var shown: Int? = null
    private val name = context.label("", 16f, palette.onSurface, bold = true)
    private val what = context.label("", 14f, palette.onSurfaceVariant)

    init {
        gravity = Gravity.CENTER_VERTICAL
        background = context.box(palette.surface, 16f, palette.outline)
        val pad = context.dpi(12f)
        setPadding(pad, context.dpi(8f), context.dpi(16f), context.dpi(8f))
        minimumHeight = context.dpi(56f)
        isClickable = true
        isFocusable = true
        addView(swatch, LayoutParams(context.dpi(40f), context.dpi(40f)))
        val words = LinearLayout(context).apply {
            orientation = VERTICAL
            setPadding(pad, 0, pad, 0)
        }
        for (t in listOf(name, what)) {
            t.maxLines = 1
            t.ellipsize = TextUtils.TruncateAt.END
            words.addView(t)
        }
        addView(words, LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
        addView(context.label("details", 14f, palette.primary, bold = true))
    }

    fun say(rgb: Int, d: Described) {
        if (rgb == shown) return
        shown = rgb
        colour.setColor(Palette.opaque(rgb))
        val hex = d.formats.first().second
        name.text = d.name
        what.text = "${d.description} · $hex"
        contentDescription = "${d.name}, ${d.description}, $hex. Tap for the details."
    }
}
