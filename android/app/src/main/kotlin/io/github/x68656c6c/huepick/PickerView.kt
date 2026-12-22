package io.github.x68656c6c.huepick

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.os.SystemClock
import android.util.TypedValue
import android.view.HapticFeedbackConstants
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import kotlin.math.ceil
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow

/**
 * The picture, what is aimed at in it, and the core's card for that.
 *
 * Android draws the picture, zoomed and moved by `Viewport`, and the marks
 * around the sample. The core samples the picture's own pixels and draws the
 * card into a bitmap that is laid over, in the part of the screen the finger
 * or pen is not in.
 */
@SuppressLint("ViewConstructor")
class PickerView(context: Context, private var palette: Palette, private var dark: Boolean) : View(context) {
    /** Called when something was picked: `pick` has it. Nothing is copied by picking. */
    var onPick: (() -> Unit)? = null

    /** What was last picked and is still up: 0xRRGGBB, and whether it is the average of an area. */
    var pick: Pair<Int, Boolean>? = null
        private set

    /** The picture that is picked from. */
    val pictureBitmap get() = picture

    /** The person asked for the card. Picking alone does not bring it up: `MainActivity` shows a strip that does. */
    var cardOpen = false
        set(value) {
            if (field == value) return
            field = value
            invalidate()
            onCardChange?.invoke()
        }

    /** The card is on the screen: it was asked for, there is something to show, and no drag that it would be in the way of. */
    val cardVisible get() = cardOpen && info != null && !dragging

    /** The card as it was last drawn. */
    internal val cardBitmap get() = card

    /** A place on the card, once it has been drawn. */
    internal val cardMiddle get() = if (cardVisible && !cardDst.isEmpty) cardDst.centerX() to cardDst.centerY() else null

    /** The strip has something to say: a colour, and no card that says it already. It stays through a drag. */
    val stripVisible get() = info != null && !cardVisible

    /** How far down the screen what is shown was aimed at. */
    val aimY get() = (live ?: pinned)?.let { s -> viewport?.toScreen(s.x, s.y)?.second } ?: 0f

    /** This touch began on the card and has not moved off as a drag: it folds the card away. */
    private var onCard = false

    /** The picture as drawn, when that is not the picture itself: through a kind of colour vision. */
    private var view: Bitmap? = null

    /** What is on the screen for the picture. */
    val shownBitmap get() = view ?: picture

    /** A finger or pen is down and has moved: the card keeps out of the way until it lifts. */
    private var dragging = false
    private var downX = 0f
    private var downY = 0f

    /** Called when a card comes up or goes away, for the back gesture. */
    var onCardChange: (() -> Unit)? = null

    /** Called when the colour shown, or whether one is, may have changed. */
    var onShown: (() -> Unit)? = null

    /** Which format the card marks as the one "copy" copies: an index into the core's four. */
    var copy = 0
        set(value) {
            field = value
            refresh()
        }

    /** The kind of colour vision the card is drawn for, as `Native.filtered` counts them. */
    var vision = 0
        set(value) {
            field = value
            refresh()
        }

    var areaMode: Boolean
        get() = gesture.areaMode
        set(value) {
            gesture.areaMode = value
        }

    /** Room the bars over the picture take at the top and bottom, which the card keeps out of. */
    var barTop = 0
    var barBottom = 0

    /** Room the system's own bars and the camera cut-out take at the sides and the bottom. */
    private var edgeLeft = 0
    private var edgeRight = 0
    private var edgeBottom = 0

    val hasPicture get() = picture != null

    /** A card is up for a colour that was picked. */
    val hasCard get() = pinned != null

    /** The colour the card is showing, 0xRRGGBB, or -1 with no card. */
    val shownRgb get() = info?.get(0) ?: -1

    /** Screen pixels to one pixel of the picture, as it is shown now. */
    val scale get() = viewport?.scale ?: 0f

    private val slop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
    private val gesture = Gesture(slop)

    /** Where the last pick was made on the screen, until a hovering pen has moved away from it. */
    private var settled: Pair<Float, Float>? = null
    private var picture: Bitmap? = null
    private var viewport: Viewport? = null

    /**
     * What the card is drawn into, and the scale of the card's own units: one
     * for the card of a single pixel and one for the taller card of an area,
     * which held sideways has to be smaller to fit.
     */
    private var card: Bitmap? = null
    private var uPoint = 1f
    private var uArea = 1f

    /** What `Native.card` last answered for the selection shown. */
    private var info: IntArray? = null

    /** A selection in the picture's pixels: it stays put when the picture is zoomed. */
    private data class Sel(val x: Float, val y: Float, val ax: Float, val ay: Float, val area: Boolean)

    /** Under the finger or pen now, and the last one picked. */
    private var live: Sel? = null
    private var pinned: Sel? = null

    /** Two fingers are down, or were in this touch: it moves the picture and picks nothing. */
    private var transforming = false
    private var lastFocusX = 0f
    private var lastFocusY = 0f
    private var lastSpan = 0f

    /** Which side the card is on; it changes only when the aim reaches the card. */
    private var cardFirst = false

    private val matrix = Matrix()
    private val bitmapPaint = Paint()
    private val cardPaint = Paint(Paint.FILTER_BITMAP_FLAG)
    private val mark = Paint(Paint.ANTI_ALIAS_FLAG)
    private val hintBox = RectF()
    private val hintPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = Type.bold
        textSize = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, 12f, resources.displayMetrics)
    }
    private val cardSrc = Rect()
    private val cardDst = RectF()

    init {
        isFocusable = true
        contentDescription = "Picture. Touch it to pick a colour."
    }

    /**
     * Shows `b` in the picture's place: the same picture as a kind of colour
     * vision sees it, or null for the picture itself. Colours are still
     * picked from the picture. The view that was shown is let go of.
     */
    fun setView(b: Bitmap?) {
        if (b === view) return
        view?.recycle()
        view = b?.takeIf { it.width == picture?.width && it.height == picture?.height }
        if (view == null) b?.recycle()
        invalidate()
    }

    fun setPicture(b: Bitmap?) {
        setView(null)
        pick = null
        picture = b
        viewport = b?.let { Viewport(it.width, it.height).apply { resize(width, height) } }
        live = null
        pinned = null
        info = null
        cardOpen = false
        onCardChange?.invoke()
        onShown?.invoke()
        invalidate()
    }

    fun setTheme(palette: Palette, dark: Boolean) {
        this.palette = palette
        this.dark = dark
        refresh()
    }

    /** Takes the card of the last pick away. False when there was none. */
    fun dismissCard(): Boolean {
        if (pinned == null) return false
        pinned = null
        pick = null
        cardOpen = false
        refresh()
        onCardChange?.invoke()
        return true
    }

    /** The bars changed size. */
    fun setBars(top: Int, bottom: Int) {
        if (top == barTop && bottom == barBottom) return
        barTop = top
        barBottom = bottom
        layoutCard()
        refresh()
    }

    /** The system's bars moved, as they do when the phone is turned. */
    fun setEdges(left: Int, right: Int, bottom: Int) {
        if (left == edgeLeft && right == edgeRight && bottom == edgeBottom) return
        edgeLeft = left
        edgeRight = right
        edgeBottom = bottom
        layoutCard()
        refresh()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        viewport?.resize(w, h)
        layoutCard()
        refresh()
    }

    /**
     * The card is 404 of its own units wide, which is about a phone's whole
     * width, and 384 tall, or up to 524 with an area's rows. It is drawn as
     * large as the screen's density asks, but never wider than the screen
     * held upright, nor more than half of it held sideways, nor taller than
     * the room between the bars.
     */
    private fun layoutCard() {
        if (width == 0 || height == 0) return
        val room = (height - barTop - max(barBottom, edgeBottom)).coerceAtLeast(1)
        val clear = (width - edgeLeft - edgeRight).coerceAtLeast(1)
        val across = if (width > height) 0.48f * clear else 0.94f * clear
        val widest = min(resources.displayMetrics.density, across / CARD_W)
        uPoint = min(widest, 0.94f * room / CARD_H_POINT).coerceAtLeast(0.5f)
        uArea = min(widest, 0.94f * room / CARD_H_AREA).coerceAtLeast(0.5f)
        // the larger of the two scales needs the larger bitmap
        val extent = Native.cardExtent(uPoint)?.takeIf { it.size == 3 && it[0] > 0 && it[1] > 0 } ?: return
        if (card?.width != extent[0] || card?.height != extent[1]) {
            card?.recycle()
            card = Bitmap.createBitmap(extent[0], extent[1], Bitmap.Config.ARGB_8888)
        }
    }

    /** Asks the core for the sample and the card of what is shown. */
    private fun refresh() {
        val s = live ?: pinned
        val (b, c) = picture to card
        removeCallbacks(catchUp)
        waiting = false
        val began = SystemClock.uptimeMillis()
        info = if (s == null || b == null || c == null) {
            null
        } else {
            Native.card(b, c, s.x, s.y, s.ax, s.ay, s.area, scaleFor(s), copy, vision, dark)?.takeIf { it.size >= 8 }
        }
        lastAsked = SystemClock.uptimeMillis()
        lastCost = lastAsked - began
        invalidate()
        onShown?.invoke()
    }

    private fun scaleFor(s: Sel) = if (s.area) uArea else uPoint

    override fun onDraw(canvas: Canvas) {
        canvas.drawColor(palette.background)
        val b = picture ?: return
        val v = viewport ?: return
        matrix.setScale(v.scale, v.scale)
        matrix.postTranslate(v.offsetX, v.offsetY)
        // close in, pixels are shown as the squares they are
        bitmapPaint.isFilterBitmap = v.scale < 2f
        canvas.drawBitmap(view ?: b, matrix, bitmapPaint)

        val i = info ?: return
        val s = live ?: pinned ?: return
        drawMarks(canvas, v, i, s)
        if (cardVisible) drawCard(canvas, v, i, s)
    }

    /** The desktop's marks: a box with bracket corners around the sample, and a crosshair broken around it. */
    private fun drawMarks(canvas: Canvas, v: Viewport, i: IntArray, s: Sel) {
        val d = resources.displayMetrics.density
        val (l, t) = v.toScreen(i[1].toFloat(), i[2].toFloat())
        val (r, bt) = v.toScreen((i[1] + i[3]).toFloat(), (i[2] + i[4]).toFloat())
        val pad = 3f * d
        var (bl, btop, br, bb) = listOf(l - pad, t - pad, r + pad, bt + pad)
        // a single pixel far out would be a speck: the box never gets smaller than a fingertip's sight of it
        val least = 18f * d
        if (br - bl < least) {
            val g = (least - (br - bl)) / 2
            bl -= g
            br += g
        }
        if (bb - btop < least) {
            val g = (least - (bb - btop)) / 2
            btop -= g
            bb += g
        }
        val hair = max(1f, d)

        val (cx, cy) = v.toScreen(s.x, s.y)
        mark.style = Paint.Style.FILL
        mark.color = palette.primary
        mark.alpha = 110
        canvas.drawRect(0f, cy - hair / 2, bl - 4 * d, cy + hair / 2, mark)
        canvas.drawRect(br + 4 * d, cy - hair / 2, width.toFloat(), cy + hair / 2, mark)
        canvas.drawRect(cx - hair / 2, 0f, cx + hair / 2, btop - 4 * d, mark)
        canvas.drawRect(cx - hair / 2, bb + 4 * d, cx + hair / 2, height.toFloat(), mark)

        mark.style = Paint.Style.STROKE
        mark.strokeWidth = hair
        mark.alpha = 128
        canvas.drawRect(bl, btop, br, bb, mark)

        mark.style = Paint.Style.FILL
        mark.alpha = 255
        val k = min(8f * d, (br - bl) / 2)
        val th = 2f * hair
        for ((x, dx) in listOf(bl to 1f, br to -1f)) {
            for ((y, dy) in listOf(btop to 1f, bb to -1f)) {
                val x0 = if (dx > 0) x - th else x - k
                val y0 = if (dy > 0) y - th else y - k
                canvas.drawRect(x0, if (dy > 0) y - th else y, x0 + k + th, (if (dy > 0) y - th else y) + th, mark)
                canvas.drawRect(if (dx > 0) x - th else x, y0, (if (dx > 0) x - th else x) + th, y0 + k + th, mark)
            }
        }
    }

    private fun drawCard(canvas: Canvas, v: Viewport, i: IntArray, s: Sel) {
        val c = card ?: return
        val (cw, ch) = i[5] to i[6]
        // the room around the card that only its shadow is in: `card_margin` in the core
        val margin = ceil(18f * scaleFor(s)).toInt()
        val (ax, ay) = v.toScreen(s.x, s.y)
        val gap = resources.displayMetrics.density * 4
        val x: Float
        val y: Float
        if (width > height) {
            // held sideways: the card is at the left or the right
            val first = edgeLeft + gap - margin
            val second = width - edgeRight - cw + margin - gap
            if (cardFirst && ax < first + cw) cardFirst = false
            if (!cardFirst && ax > second) cardFirst = true
            x = if (cardFirst) first else second
            y = barTop + (height - barTop - max(barBottom, edgeBottom) - ch) / 2f
        } else {
            val first = barTop + gap - margin
            val second = height - max(barBottom, edgeBottom) - ch + margin - gap
            if (cardFirst && ay < first + ch) cardFirst = false
            if (!cardFirst && ay > second) cardFirst = true
            x = edgeLeft + (width - edgeLeft - edgeRight - cw) / 2f
            y = if (cardFirst) first else second
        }
        cardSrc.set(0, 0, cw, ch)
        cardDst.set(x, y, x + cw, y + ch)
        canvas.drawBitmap(c, cardSrc, cardDst, cardPaint)
        drawHint(canvas, y + margin, y + ch - margin)
    }

    /** What a tap on the card does, in a tab on whichever of its edges, at `top` or `bottom`, faces the picture. */
    private fun drawHint(canvas: Canvas, top: Float, bottom: Float) {
        val d = resources.displayMetrics.density
        val m = hintPaint.fontMetrics
        val half = max(11f * d, (m.descent - m.ascent) / 2 + 3 * d)
        val wide = hintPaint.measureText(HINT) / 2 + 12 * d
        val edge = if (width > height || cardFirst) bottom else top
        val low = height - max(barBottom, edgeBottom) - half
        val cy = min(edge, low)
        val cx = cardDst.centerX()
        hintBox.set(cx - wide, cy - half, cx + wide, cy + half)
        hintPaint.style = Paint.Style.FILL
        hintPaint.color = palette.tint
        canvas.drawRoundRect(hintBox, half, half, hintPaint)
        hintPaint.style = Paint.Style.STROKE
        hintPaint.strokeWidth = max(1f, d)
        hintPaint.color = palette.outline
        canvas.drawRoundRect(hintBox, half, half, hintPaint)
        hintPaint.style = Paint.Style.FILL
        hintPaint.color = palette.primary
        canvas.drawText(HINT, cx - wide + 12 * d, cy - (m.ascent + m.descent) / 2, hintPaint)
    }

    private fun sel(a: Aim): Sel? {
        val v = viewport ?: return null
        return when (a) {
            Aim.None -> null
            is Aim.Point -> {
                val (x, y) = v.toPicture(a.x, a.y)
                // beside the picture there is nothing to pick
                if (x < 0 || y < 0 || x >= v.pictureW || y >= v.pictureH) null else Sel(x, y, 0f, 0f, false)
            }
            is Aim.Area -> {
                val (x, y) = v.toPicture(a.x, a.y)
                val (ax, ay) = v.toPicture(a.ax, a.ay)
                // an area that touches the picture is cut to it; one wholly beside it is nothing
                val beside = max(x, ax) < 0 || max(y, ay) < 0 || min(x, ax) >= v.pictureW || min(y, ay) >= v.pictureH
                if (beside) null else Sel(x, y, ax, ay, true)
            }
        }
    }

    /**
     * Shows what is aimed at now. Averaging a large area of a large photo
     * takes longer than a frame, so the core is asked again no sooner than
     * twice as long after the last answer as that answer took; the last
     * position always gets its answer.
     */
    private fun follow() {
        live = sel(gesture.aim)
        // an answer within a frame needs no holding back
        val wait = if (lastCost <= FRAME_MS) 0 else lastAsked + 2 * lastCost - SystemClock.uptimeMillis()
        if (wait <= 0) {
            refresh()
        } else if (!waiting) {
            waiting = true
            postDelayed(catchUp, wait)
        }
    }

    private val catchUp = Runnable { refresh() }
    private var waiting = false
    private var lastAsked = 0L
    private var lastCost = 0L

    /** A pen, its eraser end and a mouse can hover and so drag areas; anything else is a finger. */
    private fun tool(e: MotionEvent) = when (e.getToolType(0)) {
        MotionEvent.TOOL_TYPE_STYLUS, MotionEvent.TOOL_TYPE_ERASER, MotionEvent.TOOL_TYPE_MOUSE -> Tool.PEN
        else -> Tool.FINGER
    }

    private fun penButton(e: MotionEvent) = e.buttonState and (MotionEvent.BUTTON_STYLUS_PRIMARY or MotionEvent.BUTTON_SECONDARY) != 0

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(e: MotionEvent): Boolean {
        if (picture == null) return false
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                settled = null
                transforming = false
                dragging = false
                downX = e.x
                downY = e.y
                onCard = cardVisible && (cardDst.contains(e.x, e.y) || hintBox.contains(e.x, e.y))
                if (onCard) return true
                gesture.down(tool(e), e.x, e.y)
                if (penButton(e)) gesture.cancel()
                follow()
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                onCard = false
                // a second finger: this touch moves the picture, and picks nothing
                gesture.cancel()
                transforming = true
                measure(e, skip = -1)
                follow()
            }
            MotionEvent.ACTION_MOVE -> {
                if (transforming) {
                    transform(e)
                } else {
                    if (onCard) {
                        if (hypot(e.x - downX, e.y - downY) <= slop) return true
                        // a drag that sets out from the card is a drag like any other
                        onCard = false
                        gesture.down(tool(e), downX, downY)
                    }
                    // a drag has the whole picture to itself: the card is back when it ends
                    if (hypot(e.x - downX, e.y - downY) > slop) dragging = true
                    if (penButton(e)) gesture.cancel() else gesture.move(e.x, e.y)
                    follow()
                }
            }
            MotionEvent.ACTION_POINTER_UP -> measure(e, skip = e.actionIndex)
            MotionEvent.ACTION_UP -> {
                if (onCard) {
                    onCard = false
                    cardOpen = false
                    onShown?.invoke()
                    return true
                }
                val picked = if (transforming) Aim.None else gesture.up()
                if (transforming) gesture.up()
                transforming = false
                dragging = false
                live = null
                val s = sel(picked)
                if (s != null) {
                    // a pen hovers again the moment it lifts: the card stays on what was picked until it moves on
                    settled = e.x to e.y
                    pinned = s
                    refresh()
                    pick = info?.let { it[0] to (it[3] > 1 || it[4] > 1) }
                    onPick?.invoke()
                    performHapticFeedback(HapticFeedbackConstants.CONTEXT_CLICK)
                    onCardChange?.invoke()
                } else {
                    refresh()
                }
            }
            MotionEvent.ACTION_CANCEL -> {
                gesture.cancel()
                gesture.up()
                onCard = false
                transforming = false
                dragging = false
                follow()
            }
        }
        return true
    }

    /** Where the fingers are and how far apart, as the place to measure the next move from. */
    private fun measure(e: MotionEvent, skip: Int) {
        var (sx, sy, n) = Triple(0f, 0f, 0)
        for (p in 0 until e.pointerCount) {
            if (p == skip) continue
            sx += e.getX(p)
            sy += e.getY(p)
            n++
        }
        if (n == 0) return
        lastFocusX = sx / n
        lastFocusY = sy / n
        var span = 0f
        for (p in 0 until e.pointerCount) {
            if (p != skip) span += hypot(e.getX(p) - lastFocusX, e.getY(p) - lastFocusY)
        }
        lastSpan = span / n
    }

    private fun transform(e: MotionEvent) {
        val v = viewport ?: return
        val (fx, fy, span) = Triple(lastFocusX, lastFocusY, lastSpan)
        measure(e, skip = -1)
        v.pan(lastFocusX - fx, lastFocusY - fy)
        if (e.pointerCount >= 2 && span > 1f && lastSpan > 1f) v.zoom(lastSpan / span, lastFocusX, lastFocusY)
        invalidate()
    }

    /** A pen over the screen, or a mouse: aims without picking. */
    override fun onHoverEvent(e: MotionEvent): Boolean {
        if (picture == null) return false
        val at = settled
        if (at != null) {
            if (hypot(e.x - at.first, e.y - at.second) < 3 * slop) return true
            settled = null
        }
        when (e.actionMasked) {
            MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE -> gesture.hover(e.x, e.y)
            MotionEvent.ACTION_HOVER_EXIT -> gesture.hoverExit()
        }
        follow()
        return true
    }

    /** A mouse wheel zooms about the pointer. */
    override fun onGenericMotionEvent(e: MotionEvent): Boolean {
        if (e.actionMasked == MotionEvent.ACTION_SCROLL && e.isFromSource(InputDevice.SOURCE_CLASS_POINTER)) {
            viewport?.zoom(1.25f.pow(e.getAxisValue(MotionEvent.AXIS_VSCROLL)), e.x, e.y)
            follow()
            return true
        }
        return super.onGenericMotionEvent(e)
    }

    companion object {
        private const val HINT = "tap to shrink"

        /** The card's size in its own units, for one pixel and with all three area rows: `card_size` in the core. */
        private const val FRAME_MS = 8L
        const val CARD_W = 404f
        const val CARD_H_POINT = 384f
        const val CARD_H_AREA = 524f
    }
}
