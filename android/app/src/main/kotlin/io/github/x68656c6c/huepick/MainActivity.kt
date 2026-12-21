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

/**
 * The one screen. A picture comes in by being chosen, taken or shared; the
 * `PickerView` picks from it; what is picked is copied and kept in the history.
 */
class MainActivity : Activity() {
    private lateinit var palette: Palette
    internal lateinit var picker: PickerView
    internal lateinit var panel: HistoryPanel
    private lateinit var history: History
    private lateinit var hint: TextView
    private lateinit var topBar: LinearLayout
    private lateinit var bottomBar: LinearLayout
    private lateinit var formatChip: TextView
    private lateinit var areaChip: TextView
    private lateinit var chooseButton: TextView
    private lateinit var shootButton: TextView

    private val io = Executors.newSingleThreadExecutor()
    private val described = HashMap<Int, Described?>()
    private var copyFormat = 0
    private var backCallback: OnBackInvokedCallback? = null

    /** The picture that is open, kept so that it is back after the app was put away. */
    private val current get() = File(filesDir, "current")
    private val incoming get() = File(filesDir, "incoming")

    private val prefs get() = getSharedPreferences("huepick", Context.MODE_PRIVATE)

    private val dark get() = resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES

    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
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
        picker.onPick = ::picked
        picker.onCardChange = ::watchBack
        root.addView(picker, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT))

        hint = label(WELCOME, 16f, palette.onSurfaceVariant).apply {
            gravity = Gravity.CENTER
            setPadding(dpi(32f), 0, dpi(32f), 0)
        }
        root.addView(hint, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.CENTER))

        topBar = LinearLayout(this).apply { gravity = Gravity.CENTER_VERTICAL }
        val historyButton = pill("History", palette)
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
        topBar.addView(formatChip)
        root.addView(topBar, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.TOP))

        bottomBar = LinearLayout(this).apply { gravity = Gravity.CENTER }
        chooseButton = pill("Choose a picture", palette, filled = true)
        chooseButton.setOnClickListener { choose() }
        shootButton = pill("Take a picture", palette)
        shootButton.setOnClickListener { shoot() }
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
            picker.setEdges(l, r, b)
            insets
        }
        val bars = View.OnLayoutChangeListener { _, _, _, _, _, _, _, _, _ ->
            picker.setBars(topBar.height, if (bottomBar.visibility == View.VISIBLE) bottomBar.height else 0)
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
        for (b in listOf(chooseButton, shootButton)) (b.parent as? LinearLayout)?.removeView(b)
        val gap = { LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { marginStart = dpi(8f) } }
        if (sideways) {
            topBar.addView(chooseButton, 1, gap())
            topBar.addView(shootButton, 2, gap())
        } else {
            bottomBar.addView(chooseButton)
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
        formatChip.contentDescription = "Copies $name. Tap for the next format."
        areaChip.text = if (picker.areaMode) "Area: on" else "Area: off"
        areaChip.contentDescription = if (picker.areaMode) "A drag marks an area. Tap to pick single pixels." else "A touch picks one pixel. Tap to mark areas by dragging."
        areaChip.background = pill("", palette, filled = picker.areaMode).background
        areaChip.setTextColor(if (picker.areaMode) palette.onPrimary else palette.onSurface)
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
            say("No app on this phone offers pictures to choose from")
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
            say("No camera app was found")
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
        if (!picker.hasPicture) hint.text = "Opening…"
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
        hint.text = "Opening…"
        io.execute {
            val bitmap = Picture.open(current)
            runOnUiThread { shown(bitmap, complain = false) }
        }
    }

    private fun shown(bitmap: Bitmap?, complain: Boolean) {
        if (isDestroyed) return
        if (bitmap != null) {
            picker.setPicture(bitmap)
            panel.close()
        } else if (complain) {
            say(UNREADABLE)
        }
        hint.text = WELCOME
        hint.show(!picker.hasPicture)
    }

    // ---- a colour goes out

    private fun describe(rgb: Int): Described? = described.getOrPut(rgb and 0xffffff) { Described.parse(Native.describe(rgb)) }

    private fun picked(rgb: Int, area: Boolean) {
        history.add(Pick(rgb, System.currentTimeMillis(), area))
        val d = describe(rgb) ?: return
        val value = d.formats[copyFormat].second
        copy(value)
        picker.announceForAccessibility("${d.name}, $value, copied")
    }

    private fun copy(value: String) {
        getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("colour", value))
        // from Android 13 the system shows what was copied itself
        if (Build.VERSION.SDK_INT < 33) say("Copied $value")
    }

    private fun say(text: String) = Toast.makeText(this, text, Toast.LENGTH_SHORT).show()

    // ---- back takes away the panel, then the card, then leaves

    private fun somethingToClose() = panel.isOpen || picker.hasCard

    private fun stepBack() {
        if (panel.isOpen) panel.back() else picker.dismissCard()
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
        private const val WELCOME = "Choose a picture or take one, or share one to huepick from another app. Then touch it to pick a colour."
        private const val UNREADABLE = "That picture could not be opened"

        /** The core's copy formats, in its order, as the chip names them. */
        private val FORMATS = listOf("HEX", "RGB", "HSL", "OKLCH")
    }
}
