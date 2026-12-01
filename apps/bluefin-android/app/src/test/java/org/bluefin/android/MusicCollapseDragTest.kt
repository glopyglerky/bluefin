package org.bluefin.android

import org.junit.Assert.*
import org.junit.Test

class MusicCollapseDragTest {
    @Test fun downwardReleaseCollapsesExactlyOnce() {
        val drag = MusicCollapseDrag(8f, 72f)
        assertFalse(drag.move(1f, 5f))
        assertTrue(drag.move(2f, 30f))
        assertTrue(drag.move(10f, 100f))
        assertTrue(drag.finish())
        assertFalse(drag.finish())
    }
    @Test fun horizontalSeekCannotTurnIntoCollapse() {
        val drag = MusicCollapseDrag(8f, 72f)
        assertFalse(drag.move(20f, 1f))
        assertFalse(drag.move(30f, 120f))
        assertFalse(drag.finish())
    }
    @Test fun shortAndReversedDragsRemainExpanded() {
        for (path in listOf(listOf(10f, 50f), listOf(100f, 20f))) {
            val drag = MusicCollapseDrag(8f, 72f)
            path.forEach { drag.move(0f, it) }
            assertFalse(drag.finish())
        }
    }
    @Test fun upwardScrollDoesNotBecomeCollapse() {
        val drag = MusicCollapseDrag(8f, 72f)
        assertFalse(drag.move(0f, -30f))
        assertFalse(drag.move(0f, 130f))
        assertFalse(drag.finish())
    }
    @Test fun cancellationAndInvalidCoordinatesNeverCollapse() {
        val canceled = MusicCollapseDrag(8f, 72f)
        canceled.move(0f, 100f);canceled.cancel();assertFalse(canceled.finish())
        val invalid = MusicCollapseDrag(8f, 72f)
        invalid.move(Float.NaN, 100f);assertFalse(invalid.finish())
    }
}
