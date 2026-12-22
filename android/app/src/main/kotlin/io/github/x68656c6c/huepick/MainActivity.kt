package io.github.x68656c6c.huepick

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.view.Gravity
import android.view.View
import android.view.WindowInsets
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import java.io.File
import java.util.concurrent.Executors
import kotlin.math.max
import kotlin.math.min

/**
 * The one screen. A picture comes in by being chosen, taken or shared; the
 * `PickerView` picks from it; "Copy" copies what is picked and keeps it in
 * the history.
 */
class MainActivity : Activity() {
    private lateinit var palette: Palette
    internal lateinit var picker: PickerView
    internal lateinit var panel: HistoryPanel
    private lateinit var history: History
    private lateinit var hint: TextView
    internal lateinit var strip: Strip
    private lateinit var topBar: LinearLayout
    private lateinit var bottomBar: LinearLayout
    private lateinit var formatChip: TextView
    private lateinit var areaChip: TextView
    internal lateinit var copyButton: TextView
    internal lateinit var viewChip: TextView

    /** Which kind of colour vision the picture is shown through: an index into `VIEWS`. */
    private var view = 0

    /** The pick that is up has been copied, and so is in the history already. */
    private var copied = false
    private lateinit var chooseButton: TextView
    private lateinit var shootButton: TextView

    private val io = Executors.newSingleThreadExecutor()
    private val described = HashMap<Int, Described?>()
    private var copyFormat = 0
    private var bottomEdge = 0
    private var backCallback: OnBackInvokedCallback? = null

    /** The picture that is open, kept so that it is back after the app was put away. */
    private val current get() = File(filesDir, "current")
    private val incoming get() = File(filesDir, "incoming")

    private val prefs get() = getSharedPreferences("huepick", Context.MODE_PRIVATE)

    private val dark get() = resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES

    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
        Palette.phone(this, dark)?.let { Native.setTheme(dark, it) }
        palette = Palette(Native.theme(dark)?.takeIf { it.size == 7 } ?: Palette.FALLBACK)
        history = History(File(filesDir, "history"))
        copyFormat = prefs.getInt("copy", 0).coerceIn(0, Described.FORMATS - 1)
        build()
        // a fresh start takes the picture it was started with; a restart has it on file already
        if (saved != null || !take(intent)) restore()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        take(intent)
    }

    override fun onDestroy() {
        io.shutdown()
        super.onDestroy()
    }

    private fun build() {
        val root = FrameLayout(this)
        picker = PickerView(this, palette, dark)
        picker.copy = copyFormat
        picker.areaMode = prefs.getBoolean("area", false)
        picker.onPick = {
            copied = false
            showChips()
        }
        picker.onCardChange = {
            showChips()
            showStrip()
            watchBack()
        }
        picker.onShown = ::showStrip
        root.addView(picker, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT))

        hint = label(WELCOME, 16f, palette.onSurfaceVariant).apply {
            gravity = Gravity.CENTER
            setPadding(dpi(32f), 0, dpi(32f), 0)
        }
        root.addView(hint, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.CENTER))

        strip = Strip(this, palette)
        strip.show(false)
        strip.setOnClickListener { picker.cardOpen = true }
        root.addView(strip, FrameLayout.LayoutParams(min(dpi(400f), (resources.displayMetrics.widthPixels * 0.94f).toInt()), FrameLayout.LayoutParams.WRAP_CONTENT))

        topBar = LinearLayout(this).apply { gravity = Gravity.CENTER_VERTICAL }
        val historyButton = pill("history", palette)
        historyButton.setOnClickListener { panel.open() }
        topBar.addView(historyButton)
        topBar.addView(View(this), LinearLayout.LayoutParams(0, 0, 1f))
        areaChip = pill("", palette)
        areaChip.setOnClickListener {
            picker.areaMode = !picker.areaMode
            prefs.edit().putBoolean("area", picker.areaMode).apply()
            showChips()
        }
        topBar.addView(areaChip, LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { marginEnd = dpi(8f) })
        formatChip = pill("", palette)
        formatChip.setOnClickListener {
            copyFormat = (copyFormat + 1) % Described.FORMATS
            prefs.edit().putInt("copy", copyFormat).apply()
            picker.copy = copyFormat
            showChips()
        }
        topBar.addView(formatChip, LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { marginEnd = dpi(8f) })
        copyButton = pill("copy", palette)
        copyButton.setOnClickListener { copyPick() }
        topBar.addView(copyButton)
        root.addView(topBar, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.TOP))

        bottomBar = LinearLayout(this).apply { gravity = Gravity.CENTER }
        chooseButton = pill("open picture", palette)
        chooseButton.contentDescription = "Choose a picture"
        chooseButton.setOnClickListener { choose() }
        // short: three buttons share the width of a phone here
        shootButton = pill("camera", palette)
        shootButton.contentDescription = "Take a picture"
        shootButton.setOnClickListener { shoot() }
        viewChip = pill("", palette)
        viewChip.setOnClickListener {
            view = (view + 1) % VIEWS.size
            picker.vision = view
            showChips()
            look()
        }
        root.addView(bottomBar, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM))

        panel = HistoryPanel(this, history, palette, ::describe, ::copy)
        panel.onChange = ::watchBack
        root.addView(panel, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT))

        // drawn edge to edge: the bars keep clear of the status bar, the camera cut-out and the gesture bar
        root.setOnApplyWindowInsetsListener { _, insets ->
            val (l, t, r, b) = edges(insets)
            val pad = dpi(12f)
            topBar.setPadding(l + pad, t + dpi(8f), r + pad, dpi(8f))
            bottomBar.setPadding(l + pad, dpi(8f), r + pad, b + dpi(12f))
            panel.setInsets(t, b)
            bottomEdge = b
            picker.setEdges(l, r, b)
            insets
        }
        val bars = View.OnLayoutChangeListener { _, _, _, _, _, _, _, _, _ ->
            picker.setBars(topBar.height, if (bottomBar.visibility == View.VISIBLE) bottomBar.height else 0)
            showStrip()
        }
        topBar.addOnLayoutChangeListener(bars)
        bottomBar.addOnLayoutChangeListener(bars)

        showChips()
        arrange()
        setContentView(root)
    }

    /**
     * Held upright the two ways to get a picture are at the bottom, under
     * the thumb. Held sideways there is no height to spare for a second
     * bar, and they go in the one at the top.
     */
    private fun arrange() {
        val sideways = resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
        for (b in listOf(viewChip, chooseButton, shootButton)) (b.parent as? LinearLayout)?.removeView(b)
        val gap = { LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { marginStart = dpi(8f) } }
        if (sideways) {
            topBar.addView(chooseButton, 1, gap())
            topBar.addView(shootButton, 2, gap())
            topBar.addView(viewChip, 3, gap())
        } else {
            bottomBar.addView(viewChip)
            bottomBar.addView(chooseButton, gap())
            bottomBar.addView(shootButton, gap())
        }
        bottomBar.show(!sideways)
    }

    override fun onConfigurationChanged(config: Configuration) {
        super.onConfigurationChanged(config)
        arrange()
    }

    private fun edges(insets: WindowInsets): List<Int> = if (Build.VERSION.SDK_INT >= 30) {
        val i = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
        listOf(i.left, i.top, i.right, i.bottom)
    } else {
        @Suppress("DEPRECATION")
        listOf(insets.systemWindowInsetLeft, insets.systemWindowInsetTop, insets.systemWindowInsetRight, insets.systemWindowInsetBottom)
    }

    private fun showChips() {
        val name = FORMATS[copyFormat]
        formatChip.text = name
        formatChip.contentDescription = "Copies ${name.uppercase()}. Tap for the next format."
        areaChip.text = if (picker.areaMode) "area: on" else "area: off"
        areaChip.contentDescription = if (picker.areaMode) "A drag marks an area. Tap to pick single pixels." else "A touch picks one pixel. Tap to mark areas by dragging."
        areaChip.dress(palette, if (picker.areaMode) Look.ON else Look.PLAIN)
        val ready = picker.pick != null
        // one button stands out: the way to get a picture, then the way to get its colour
        copyButton.dress(palette, if (ready) Look.MAIN else Look.PLAIN)
        copyButton.alpha = if (ready) 1f else 0.4f
        chooseButton.dress(palette, if (picker.hasPicture) Look.PLAIN else Look.MAIN)
        copyButton.contentDescription = if (ready) "Copy the picked colour as ${name.uppercase()}, and keep it in the history" else "Copy. Pick a colour first."
        viewChip.text = "view: ${VIEWS[view]}"
        viewChip.contentDescription = "The picture is shown ${VIEW_SAID[view]}. Tap for the next kind of colour vision."
        viewChip.dress(palette, if (view != 0) Look.ON else Look.PLAIN)
    }

    /** The strip is under the top bar, not over the bottom one. It changes place only when the aim reaches it. */
    private var stripFirst = false

    /** The strip says what is aimed at or picked, out of the way of it. */
    private fun showStrip() {
        val d = if (picker.stripVisible) describe(picker.shownRgb) else null
        strip.show(d != null)
        if (d == null) return
        strip.say(picker.shownRgb, d)
        val gap = dpi(8f)
        val below = max(picker.barBottom, bottomEdge) + gap
        // its own height, with room for a fingertip beside it
        val reach = max(strip.height, dpi(56f)) + dpi(32f)
        if (stripFirst && picker.aimY < picker.barTop + gap + reach) stripFirst = false
        if (!stripFirst && picker.aimY > picker.height - below - reach) stripFirst = true
        val side = Gravity.CENTER_HORIZONTAL or if (stripFirst) Gravity.TOP else Gravity.BOTTOM
        val at = strip.layoutParams as FrameLayout.LayoutParams
        if (at.gravity == side && at.topMargin == picker.barTop + gap && at.bottomMargin == below) return
        at.gravity = side
        at.topMargin = picker.barTop + gap
        at.bottomMargin = below
        strip.layoutParams = at
    }

    /**
     * Shows the picture through the kind of colour vision that is chosen.
     * The whole picture is worked out once, off the main thread; until it is
     * ready the picture itself is shown. Picking reads the picture itself.
     */
    private fun look() {
        picker.setView(null)
        val (src, want) = (picker.pictureBitmap ?: return) to view
        if (want == 0) return
        io.execute {
            val out = try {
                Bitmap.createBitmap(src.width, src.height, Bitmap.Config.ARGB_8888).takeIf { Native.filtered(src, it, want) }
            } catch (_: OutOfMemoryError) {
                null
            }
            runOnUiThread {
                // the picture or the choice may have changed while this one was made
                if (out != null && !isDestroyed && picker.pictureBitmap === src && view == want) picker.setView(out) else out?.recycle()
                if (out == null) say("this picture is too large to show that way")
            }
        }
    }

    // ---- a picture comes in

    /** The picture an intent carries, if it carries one. */
    private fun take(intent: Intent?): Boolean {
        // brought back from the recent apps, the intent is the old one and its picture can no longer be read
        if (intent == null || intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return false
        val uri = when (intent.action) {
            Intent.ACTION_SEND -> if (Build.VERSION.SDK_INT >= 33) {
                intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
            } else {
                // another app decides what is in here: anything but a Uri is no picture
                @Suppress("DEPRECATION")
                intent.getParcelableExtra<android.os.Parcelable>(Intent.EXTRA_STREAM) as? Uri
            }
            Intent.ACTION_VIEW -> intent.data
            else -> return false
        }
        open(uri)
        return true
    }

    private fun choose() {
        val pick = Intent(Intent.ACTION_GET_CONTENT).addCategory(Intent.CATEGORY_OPENABLE).setType("image/*")
        try {
            @Suppress("DEPRECATION")
            startActivityForResult(pick, CHOOSE)
        } catch (_: ActivityNotFoundException) {
            say("no app on this phone offers pictures to choose from")
        }
    }

    private fun shoot() {
        val to = PhotoProvider.uri(this)
        PhotoProvider.shot(this).delete()
        val capture = Intent(android.provider.MediaStore.ACTION_IMAGE_CAPTURE)
            .putExtra(android.provider.MediaStore.EXTRA_OUTPUT, to)
            .addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION)
        capture.clipData = ClipData.newRawUri("", to)
        try {
            @Suppress("DEPRECATION")
            startActivityForResult(capture, SHOOT)
        } catch (_: ActivityNotFoundException) {
            say("no camera app was found")
        }
    }

    @Deprecated("the framework's own way to get a result, used so that the app needs no support library")
    override fun onActivityResult(request: Int, result: Int, data: Intent?) {
        if (result != RESULT_OK) return
        when (request) {
            CHOOSE -> open(data?.data)
            SHOOT -> open(Uri.fromFile(PhotoProvider.shot(this)))
        }
    }

    /** Copies the picture in and decodes it, off the main thread; a picture that cannot be opened leaves the one that is. */
    private fun open(uri: Uri?) {
        if (uri == null) {
            say(UNREADABLE)
            return
        }
        if (!picker.hasPicture) hint.text = "opening…"
        io.execute {
            val bitmap = if (Picture.keep(contentResolver, uri, incoming)) Picture.open(incoming) else null
            if (bitmap != null) {
                current.delete()
                incoming.renameTo(current)
            } else {
                incoming.delete()
            }
            // the camera's photo has been copied; the original is tens of megabytes
            PhotoProvider.shot(this).delete()
            // nothing was open and this could not be: the picture from last time, if there is one
            val shownInstead = if (bitmap == null && !picker.hasPicture && current.exists()) Picture.open(current) else null
            runOnUiThread {
                shown(bitmap ?: shownInstead, complain = false)
                if (bitmap == null) say(UNREADABLE)
            }
        }
    }

    private fun restore() {
        if (!current.exists()) return
        hint.text = "opening…"
        io.execute {
            val bitmap = Picture.open(current)
            runOnUiThread { shown(bitmap, complain = false) }
        }
    }

    private fun shown(bitmap: Bitmap?, complain: Boolean) {
        if (isDestroyed) return
        if (bitmap != null) {
            picker.setPicture(bitmap)
            copied = false
            showChips()
            look()
            panel.close()
        } else if (complain) {
            say(UNREADABLE)
        }
        hint.text = WELCOME
        hint.show(!picker.hasPicture)
    }

    // ---- a colour goes out

    private fun describe(rgb: Int): Described? {
        // a drag over a photo passes thousands of colours
        if (described.size > 1000) described.clear()
        return described.getOrPut(rgb and 0xffffff) { Described.parse(Native.describe(rgb)) }
    }

    /** Copies what is picked, in the chosen format. The history keeps what was copied, once. */
    private fun copyPick() {
        val (rgb, area) = picker.pick ?: return say("touch the picture to pick a colour first")
        if (!copied) history.add(Pick(rgb, System.currentTimeMillis(), area))
        copied = true
        val d = describe(rgb) ?: return
        val value = d.formats[copyFormat].second
        copy(value)
        picker.announceForAccessibility("${d.name}, $value, copied")
    }

    private fun copy(value: String) {
        getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("colour", value))
        // from Android 13 the system shows what was copied itself
        if (Build.VERSION.SDK_INT < 33) say("copied $value")
    }

    private fun say(text: String) = Toast.makeText(this, text, Toast.LENGTH_SHORT).show()

    // ---- back takes away the panel, then the card, then the pick, then leaves

    private fun somethingToClose() = panel.isOpen || picker.hasCard

    private fun stepBack() {
        if (panel.isOpen) panel.back() else if (picker.cardOpen && picker.hasCard) picker.cardOpen = false else picker.dismissCard()
    }

    /** From Android 13 the system asks ahead of time whether back is ours. */
    private fun watchBack() {
        if (Build.VERSION.SDK_INT < 33) return
        val want = somethingToClose()
        if (want && backCallback == null) {
            backCallback = OnBackInvokedCallback { stepBack() }.also {
                onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, it)
            }
        } else if (!want) {
            backCallback?.let(onBackInvokedDispatcher::unregisterOnBackInvokedCallback)
            backCallback = null
        }
    }

    @Deprecated("before Android 13")
    override fun onBackPressed() {
        if (somethingToClose()) {
            stepBack()
        } else {
            @Suppress("DEPRECATION")
            super.onBackPressed()
        }
    }

    companion object {
        private const val CHOOSE = 1
        private const val SHOOT = 2
        private const val WELCOME = "choose a picture or take one, or share one to huepick from another app. then touch it to pick a colour, and \"copy\" to copy it."

        /** The kinds of colour vision the picture can be shown through, in the bridge's order. */
        private val VIEWS = listOf("normal", "protan", "deutan", "tritan", "greyscale")
        private val VIEW_SAID = listOf("as it is", "as protan eyes see it", "as deutan eyes see it", "as tritan eyes see it", "without colour")
        private const val UNREADABLE = "that picture could not be opened"

        /**
         * The core's copy formats, in its order, as the chip names them. All
         * of huepick's words are in small letters, as the owner prefers; a
         * colour's name and codes are its own.
         */
        private val FORMATS = listOf("hex", "rgb", "hsl", "oklch")
    }
}
