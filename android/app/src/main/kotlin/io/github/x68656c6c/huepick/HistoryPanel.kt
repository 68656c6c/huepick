package io.github.x68656c6c.huepick

import android.annotation.SuppressLint
import android.app.Dialog
import android.content.Context
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.BaseAdapter
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ListView
import android.widget.ScrollView
import android.widget.TextView
import kotlin.math.min

/**
 * The colours picked so far, in a panel that comes in from the left over the
 * picture. A row opens that colour: every format with a button to copy it,
 * and how each kind of colour vision sees it.
 */
@SuppressLint("ViewConstructor")
class HistoryPanel(
    context: Context,
    private val history: History,
    private var palette: Palette,
    private val describe: (Int) -> Described?,
    private val copy: (String) -> Unit,
) : FrameLayout(context) {
    /** Called when the panel opens, closes or changes page, for the back gesture. */
    var onChange: (() -> Unit)? = null

    val isOpen get() = visibility == View.VISIBLE

    private val scrim = View(context)
    private val panel = LinearLayout(context)
    internal val list = ListView(context)
    private val empty: TextView
    private var clear: View? = null
    private val listPage = LinearLayout(context)
    private val detailPage = ScrollView(context)
    private var picks: List<Pick> = emptyList()
    private var insetTop = 0
    private var insetBottom = 0

    private val rows = object : BaseAdapter() {
        override fun getCount() = picks.size

        override fun getItem(i: Int) = picks[i]

        override fun getItemId(i: Int) = picks[i].at

        override fun getView(i: Int, old: View?, parent: ViewGroup?): View = row(picks[i])
    }

    init {
        visibility = View.GONE
        scrim.setBackgroundColor(0x99000000.toInt())
        scrim.contentDescription = "Close history"
        scrim.setOnClickListener { close() }
        addView(scrim, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))

        panel.orientation = LinearLayout.VERTICAL
        panel.isClickable = true
        val width = min(context.dpi(360f), (resources.displayMetrics.widthPixels * 0.88f).toInt())
        addView(panel, LayoutParams(width, LayoutParams.MATCH_PARENT, Gravity.START))

        listPage.orientation = LinearLayout.VERTICAL
        empty = context.label("nothing copied yet. colours you copy are kept here.", 15f, palette.onSurfaceVariant)
        list.adapter = rows
        list.divider = null
        list.setOnItemClickListener { _, _, i, _ -> open(picks[i]) }
        panel.addView(listPage, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        panel.addView(detailPage, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        build()
    }

    fun setTheme(palette: Palette) {
        this.palette = palette
        build()
    }

    /** Room the status and navigation bars take. */
    fun setInsets(top: Int, bottom: Int) {
        insetTop = top
        insetBottom = bottom
        build()
    }

    fun open() {
        showList()
        visibility = View.VISIBLE
        panel.translationX = -panel.layoutParams.width.toFloat()
        panel.animate().translationX(0f).setDuration(180).start()
        scrim.alpha = 0f
        scrim.animate().alpha(1f).setDuration(180).start()
        onChange?.invoke()
    }

    fun close() {
        if (!isOpen) return
        scrim.animate().alpha(0f).setDuration(150).start()
        panel.animate().translationX(-panel.width.toFloat()).setDuration(150).withEndAction {
            visibility = View.GONE
            onChange?.invoke()
        }.start()
    }

    /** One step back: from a colour to the list, from the list to the picture. */
    fun back() {
        if (detailPage.visibility == View.VISIBLE) showList() else close()
    }

    /** The list is read again: a colour was picked. */
    fun reload() {
        picks = history.all()
        rows.notifyDataSetChanged()
        empty.show(picks.isEmpty())
        list.show(picks.isNotEmpty())
        clear?.show(picks.isNotEmpty())
    }

    private fun build() {
        panel.background = context.box(palette.surface, 0f)
        panel.setPadding(0, insetTop, 0, insetBottom)
        val pad = context.dpi(16f)

        listPage.removeAllViews()
        val head = LinearLayout(context).apply {
            gravity = Gravity.CENTER_VERTICAL
            setPadding(pad, context.dpi(8f), context.dpi(8f), context.dpi(8f))
        }
        // as tall without its button as with it
        head.minimumHeight = context.dpi(64f)
        head.addView(context.label("history", 20f, palette.onSurface, bold = true), LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
        val clear = context.pill("clear", palette).apply { contentDescription = "Clear history" }
        clear.setOnClickListener { confirmClear() }
        head.addView(clear)
        this.clear = clear
        listPage.addView(head)
        empty.setTextColor(palette.onSurfaceVariant)
        empty.setPadding(pad, pad, pad, pad)
        (empty.parent as? ViewGroup)?.removeView(empty)
        (list.parent as? ViewGroup)?.removeView(list)
        listPage.addView(empty)
        listPage.addView(list, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
        reload()
        if (detailPage.visibility == View.VISIBLE) showList()
    }

    private fun showList() {
        detailPage.show(false)
        listPage.show(true)
        reload()
        onChange?.invoke()
    }

    private fun confirmClear() {
        if (picks.isEmpty()) return
        val dialog = Dialog(context)
        val pad = context.dpi(24f)
        val page = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            background = context.box(palette.surface, 16f, palette.outline)
            setPadding(pad, pad, pad, context.dpi(16f))
        }
        val what = if (picks.size == 1) "remove the one colour in the history?" else "remove all ${picks.size} colours from the history?"
        page.addView(context.label(what, 16f, palette.onSurface))
        val buttons = LinearLayout(context).apply {
            gravity = Gravity.END
            setPadding(0, context.dpi(20f), 0, 0)
        }
        val keep = context.pill("keep", palette)
        keep.setOnClickListener { dialog.dismiss() }
        buttons.addView(keep)
        val sure = context.pill("clear", palette, Look.MAIN)
        sure.setOnClickListener {
            history.clear()
            reload()
            dialog.dismiss()
        }
        buttons.addView(sure, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply { marginStart = context.dpi(8f) })
        page.addView(buttons)
        dialog.setContentView(page)
        dialog.window?.apply {
            setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
            setLayout(min(context.dpi(360f), (resources.displayMetrics.widthPixels * 0.88f).toInt()), ViewGroup.LayoutParams.WRAP_CONTENT)
        }
        dialog.show()
        confirm = dialog
    }

    /** The question before the history is cleared, once it was asked. */
    internal var confirm: Dialog? = null
        private set

    private fun row(p: Pick): View {
        val d = describe(p.rgb)
        val hex = d?.formats?.firstOrNull()?.second ?: "#%06X".format(p.rgb)
        val line = LinearLayout(context).apply {
            gravity = Gravity.CENTER_VERTICAL
            setPadding(context.dpi(16f), context.dpi(8f), context.dpi(16f), context.dpi(8f))
            minimumHeight = context.dpi(64f)
            contentDescription = "${d?.name ?: hex}, $hex${if (p.area) ", area average" else ""}"
        }
        val sw = View(context).apply { background = context.swatch(p.rgb, palette) }
        line.addView(sw, LinearLayout.LayoutParams(context.dpi(44f), context.dpi(44f)))
        val text = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(context.dpi(14f), 0, 0, 0)
        }
        text.addView(context.label(d?.name ?: hex, 16f, palette.onSurface, bold = true).apply { maxLines = 1 })
        text.addView(context.label(if (p.area) "$hex · area average" else hex, 14f, palette.onSurfaceVariant))
        line.addView(text, LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
        return line
    }

    /** The page for one colour. */
    private fun open(p: Pick) {
        val d = describe(p.rgb) ?: return
        val pad = context.dpi(16f)
        val page = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, context.dpi(8f), pad, pad)
        }
        val back = context.pill("‹ history", palette).apply { contentDescription = "Back to the history" }
        back.setOnClickListener { showList() }
        page.addView(back, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT))

        val sw = View(context).apply { background = context.swatch(p.rgb, palette, 12f) }
        page.addView(sw, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, context.dpi(96f)).apply { topMargin = context.dpi(12f) })
        page.addView(context.label(d.name, 22f, palette.onSurface, bold = true).apply { setPadding(0, context.dpi(12f), 0, 0) })
        val what = d.description + if (p.area) " · area average" else ""
        page.addView(context.label(what, 14f, palette.onSurfaceVariant))

        for ((name, value) in d.formats) {
            val line = LinearLayout(context).apply {
                gravity = Gravity.CENTER_VERTICAL
                setPadding(0, context.dpi(6f), 0, context.dpi(6f))
            }
            val text = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
            text.addView(context.label(name.lowercase(), 12f, palette.onSurfaceVariant))
            text.addView(context.label(value, 16f, palette.onSurface).apply { setTextIsSelectable(true) })
            line.addView(text, LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
            val button = context.pill("copy", palette).apply { contentDescription = "Copy $name, $value" }
            button.setOnClickListener { copy(value) }
            line.addView(button)
            page.addView(line)
        }

        page.addView(context.label("how it looks", 14f, palette.primary, bold = true).apply { setPadding(0, context.dpi(16f), 0, context.dpi(4f)) })
        for (v in d.visions) {
            val seen = v.hex.removePrefix("#").toIntOrNull(16) ?: continue
            val line = LinearLayout(context).apply {
                gravity = Gravity.CENTER_VERTICAL
                minimumHeight = context.dpi(48f)
                isClickable = true
                contentDescription = "${v.label}: ${v.name}, ${v.hex}. Copies the hex."
                setOnClickListener { copy(v.hex) }
            }
            line.addView(View(context).apply { background = context.swatch(seen, palette, 6f) }, LinearLayout.LayoutParams(context.dpi(28f), context.dpi(28f)))
            line.addView(context.label(v.label.lowercase(), 14f, palette.onSurfaceVariant).apply { setPadding(context.dpi(12f), 0, 0, 0) }, LinearLayout.LayoutParams(context.dpi(92f), LayoutParams.WRAP_CONTENT))
            line.addView(context.label("${v.name} · ${v.hex}", 14f, palette.onSurface), LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
            page.addView(line)
        }

        val remove = context.pill("remove from history", palette)
        remove.setOnClickListener {
            history.remove(p)
            showList()
        }
        page.addView(remove, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply { topMargin = context.dpi(16f) })

        detailPage.removeAllViews()
        detailPage.addView(page)
        detailPage.scrollTo(0, 0)
        listPage.show(false)
        detailPage.show(true)
        onChange?.invoke()
    }
}
