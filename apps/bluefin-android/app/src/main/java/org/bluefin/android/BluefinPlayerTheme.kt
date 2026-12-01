package org.bluefin.android

import android.content.res.ColorStateList
import android.graphics.Color
import android.view.View
import android.view.ViewGroup
import android.widget.ImageView
import android.widget.TextView
import androidx.media3.ui.DefaultTimeBar
import androidx.media3.ui.PlayerControlView
import androidx.media3.ui.PlayerView

/** Theme only the native controls; video frames, artwork and subtitle accessibility settings stay media-owned. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
internal fun PlayerView.applyBluefinPlayerColors() {
    val background = context.getColor(R.color.bluefin_icon_background)
    val foreground = context.getColor(R.color.bluefin_icon_foreground)
    val periwinkle = context.getColor(R.color.bluefin_icon_waves)
    setBackgroundColor(background)
    setShutterBackgroundColor(background)
    val tint = ColorStateList(arrayOf(
        intArrayOf(android.R.attr.state_focused), intArrayOf(android.R.attr.state_pressed),
        intArrayOf(android.R.attr.state_selected), intArrayOf()),
        intArrayOf(periwinkle, periwinkle, periwinkle, foreground))
    fun name(view: View) = runCatching { view.resources.getResourceEntryName(view.id) }.getOrDefault("")
    fun colorControl(view: View) {
        val id = name(view)
        if (id in setOf("exo_bottom_bar", "exo_extra_controls_scroll_view")) view.setBackgroundColor(background)
        if (id == "exo_controls_background") view.setBackgroundColor(Color.TRANSPARENT)
        if (view is TextView) view.setTextColor(if (id == "exo_position") periwinkle else foreground)
        if (view is ImageView) view.imageTintList = tint
        if (view is DefaultTimeBar) {
            view.setPlayedColor(periwinkle); view.setScrubberColor(periwinkle)
            view.setBufferedColor(foreground); view.setUnplayedColor(foreground)
            view.setAdMarkerColor(periwinkle); view.setPlayedAdMarkerColor(periwinkle)
        }
        if (view is ViewGroup) for (index in 0 until view.childCount) colorControl(view.getChildAt(index))
    }
    fun findControls(view: View) {
        if (view is PlayerControlView) colorControl(view)
        else if (view is ViewGroup) for (index in 0 until view.childCount) findControls(view.getChildAt(index))
    }
    findControls(this)
}
