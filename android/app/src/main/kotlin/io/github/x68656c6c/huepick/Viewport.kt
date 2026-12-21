package io.github.x68656c6c.huepick

import kotlin.math.max
import kotlin.math.min

/**
 * Where the picture sits in the view: a scale, in screen pixels to one pixel
 * of the picture, and the screen position of the picture's top left.
 */
class Viewport(val pictureW: Int, val pictureH: Int) {
    var scale = 1f
        private set
    var offsetX = 0f
        private set
    var offsetY = 0f
        private set

    private var viewW = 0
    private var viewH = 0
    private var fitted = false

    /** The scale at which the whole picture just fits. */
    val fit: Float
        get() = if (viewW == 0 || viewH == 0) 1f else min(viewW.toFloat() / pictureW, viewH.toFloat() / pictureH)

    /** As far in as one can go: far enough to tell single pixels apart with a finger. */
    val closest: Float
        get() = max(fit, MAX_SCALE)

    /** The first size fits the picture and centres it; later ones keep the zoom and what is in the middle. */
    fun resize(w: Int, h: Int) {
        if (w <= 0 || h <= 0) return
        if (!fitted) {
            viewW = w
            viewH = h
            scale = fit
            fitted = true
            clamp()
            return
        }
        val (cx, cy) = toPicture(viewW / 2f, viewH / 2f)
        val wasFit = scale <= fit
        viewW = w
        viewH = h
        scale = if (wasFit) fit else scale.coerceIn(fit, closest)
        offsetX = w / 2f - cx * scale
        offsetY = h / 2f - cy * scale
        clamp()
    }

    fun toPicture(sx: Float, sy: Float): Pair<Float, Float> = (sx - offsetX) / scale to (sy - offsetY) / scale

    fun toScreen(px: Float, py: Float): Pair<Float, Float> = px * scale + offsetX to py * scale + offsetY

    /** Zooms by `factor`, keeping what is under (focusX, focusY) under it. */
    fun zoom(factor: Float, focusX: Float, focusY: Float) {
        if (!factor.isFinite() || factor <= 0f) return
        val (px, py) = toPicture(focusX, focusY)
        scale = (scale * factor).coerceIn(fit, closest)
        offsetX = focusX - px * scale
        offsetY = focusY - py * scale
        clamp()
    }

    fun pan(dx: Float, dy: Float) {
        offsetX += dx
        offsetY += dy
        clamp()
    }

    /**
     * A picture smaller than the view sits in its middle. A larger one can
     * be pulled `SLACK` of the view away from each edge: the edges of the
     * screen belong to the system's back gesture and to the bars, and what
     * is at the picture's edge has to be reachable too.
     */
    private fun clamp() {
        val (w, h) = pictureW * scale to pictureH * scale
        val (sx, sy) = SLACK * viewW to SLACK * viewH
        offsetX = if (w <= viewW) (viewW - w) / 2f else offsetX.coerceIn(viewW - w - sx, sx)
        offsetY = if (h <= viewH) (viewH - h) / 2f else offsetY.coerceIn(viewH - h - sy, sy)
    }

    companion object {
        const val MAX_SCALE = 48f
        const val SLACK = 0.3f
    }
}
