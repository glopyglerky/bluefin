package org.bluefin.android

import kotlin.math.abs

/** Direction is decided once. A horizontal control drag never becomes collapse. */
internal class MusicCollapseDrag(private val slop: Float, private val distance: Float) {
    private enum class Axis { UNDECIDED, DOWN, OTHER }
    private var axis = Axis.UNDECIDED
    private var latestY = 0f
    private var ended = false

    fun move(x: Float, y: Float): Boolean {
        if (ended || !x.isFinite() || !y.isFinite()) { cancel(); return false }
        latestY = y
        if (axis == Axis.UNDECIDED && maxOf(abs(x), abs(y)) > slop) {
            axis = if (y > abs(x) * 1.25f) Axis.DOWN else Axis.OTHER
        }
        return axis == Axis.DOWN
    }

    fun finish(): Boolean {
        val collapse = !ended && axis == Axis.DOWN && latestY >= distance
        ended = true
        return collapse
    }

    fun cancel() { ended = true }
}
