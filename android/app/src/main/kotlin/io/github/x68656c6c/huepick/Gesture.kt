package io.github.x68656c6c.huepick

import kotlin.math.abs

/** What is doing the pointing. A pen can hover; a mouse counts as one. */
enum class Tool { FINGER, PEN }

/** What is aimed at, in the coordinates the events came in. */
sealed interface Aim {
    data object None : Aim
    data class Point(val x: Float, val y: Float) : Aim
    data class Area(val ax: Float, val ay: Float, val x: Float, val y: Float) : Aim
}

/**
 * Turns presses, moves and hovers into what is aimed at and what gets picked.
 *
 * A finger aims while it is down and picks the point it is lifted from. A
 * pen aims while it hovers; touching down and lifting picks that point, and
 * dragging marks an area, as a mouse does on the desktop. With `areaMode` a
 * finger marks areas the way a pen does. A drag only counts once it has left
 * `slop` around where it began.
 */
class Gesture(private val slop: Float) {
    var areaMode = false

    var aim: Aim = Aim.None
        private set

    private var down = false
    private var marking = false
    private var dragged = false
    private var cancelled = false
    private var startX = 0f
    private var startY = 0f

    fun down(tool: Tool, x: Float, y: Float) {
        down = true
        cancelled = false
        dragged = false
        marking = tool == Tool.PEN || areaMode
        startX = x
        startY = y
        aim = Aim.Point(x, y)
    }

    fun move(x: Float, y: Float) {
        if (!down || cancelled) return
        if (!marking) {
            aim = Aim.Point(x, y)
            return
        }
        if (abs(x - startX) > slop || abs(y - startY) > slop) dragged = true
        // a touch that has not become a drag stays the point it began at
        aim = if (dragged) Aim.Area(startX, startY, x, y) else Aim.Point(startX, startY)
    }

    /** Ends the press. What was picked, or `None` after a cancel. */
    fun up(): Aim {
        val picked = if (down && !cancelled) aim else Aim.None
        down = false
        cancelled = false
        aim = Aim.None
        return picked
    }

    /** A pen over the screen without touching it. */
    fun hover(x: Float, y: Float) {
        if (!down) aim = Aim.Point(x, y)
    }

    fun hoverExit() {
        if (!down) aim = Aim.None
    }

    /** A second finger, the pen's button or the system taking the touch away. Nothing is picked when it lifts. */
    fun cancel() {
        if (down) cancelled = true
        aim = Aim.None
    }
}
