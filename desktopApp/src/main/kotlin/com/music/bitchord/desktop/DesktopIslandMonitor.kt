package com.music.bitchord.desktop

import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.awt.GraphicsDevice
import java.awt.GraphicsEnvironment

/** A monitor AWT can see, in device order. */
internal data class IslandMonitor(val index: Int, val label: String, val isPrimary: Boolean)

/** A screen rectangle in dp, with the scale that produced it. */
internal data class ScreenRect(
    val left: Dp,
    val top: Dp,
    val width: Dp,
    val height: Dp,
    val scale: Float = 1f,
)

/** The bounds of [device] in dp. */
internal fun screenRectOf(device: GraphicsDevice): ScreenRect {
    val configuration = device.defaultConfiguration
    val bounds = configuration.bounds
    val scale = configuration.defaultTransform.scaleX.toFloat().coerceAtLeast(1f)
    return ScreenRect(
        left = (bounds.x / scale).dp,
        top = (bounds.y / scale).dp,
        width = (bounds.width / scale).dp,
        height = (bounds.height / scale).dp,
        scale = scale,
    )
}

/** The primary screen bounds in dp. */
internal fun primaryScreen(): ScreenRect {
    val device = try {
        GraphicsEnvironment.getLocalGraphicsEnvironment().defaultScreenDevice
    } catch (_: Exception) {
        null
    } ?: return ScreenRect(0.dp, 0.dp, 1920.dp, 1080.dp)
    return screenRectOf(device)
}

/**
 * Which monitor the Dynamic Island lives on.
 *
 * The choice is stored in the same [DesktopPersistence] store as the dynamic_island
 * switch, under island_monitor, and is read when the application starts. A monitor
 * that is no longer there (unplugged) falls back to the primary monitor, so the island
 * can never strand itself on a screen that does not exist.
 */
internal object DesktopIslandMonitor {
    internal const val KEY_ISLAND_MONITOR = "island_monitor"

    private val persistence = DesktopPersistence()

    private val _selected = MutableStateFlow(readStored())
    val selected: StateFlow<Int> = _selected.asStateFlow()

    /** Monitors AWT can see, labelled "Monitor 1 (Utama)", "Monitor 2", and so on. */
    fun availableMonitors(): List<IslandMonitor> {
        val devices = try {
            GraphicsEnvironment.getLocalGraphicsEnvironment().screenDevices.toList()
        } catch (_: Exception) {
            emptyList()
        }
        if (devices.isEmpty()) return listOf(IslandMonitor(0, "Monitor 1 (Utama)", true))
        val primary = try {
            GraphicsEnvironment.getLocalGraphicsEnvironment().defaultScreenDevice
        } catch (_: Exception) {
            null
        }
        return devices.mapIndexed { index, device ->
            val isPrimary = device == primary || (primary == null && index == 0)
            IslandMonitor(
                index = index,
                label = "Monitor ${index + 1}" + if (isPrimary) " (Utama)" else "",
                isPrimary = isPrimary,
            )
        }
    }

    /** The index of the primary monitor, or 0 when there is only one to pick. */
    fun primaryIndex(): Int =
        availableMonitors().indexOfFirst { it.isPrimary }.takeIf { it >= 0 } ?: 0

    /**
     * The stored choice, clamped to a monitor that is still detected; the primary
     * monitor when the stored one is gone.
     */
    fun selectedIndex(): Int {
        val stored = _selected.value
        val count = availableMonitors().size
        return if (stored in 0 until count) stored else primaryIndex()
    }

    fun select(index: Int) {
        val clamped = index.coerceIn(0, (availableMonitors().size - 1).coerceAtLeast(0))
        _selected.value = clamped
        persistence.saveInt(KEY_ISLAND_MONITOR, clamped)
    }

    /** The screen rectangle of the selected monitor. */
    fun selectedScreen(): ScreenRect = screenFor(selectedIndex())

    /** The screen rectangle of monitor [index], or the primary when it is not there. */
    fun screenFor(index: Int): ScreenRect {
        val devices = try {
            GraphicsEnvironment.getLocalGraphicsEnvironment().screenDevices
        } catch (_: Exception) {
            null
        }
        val device = devices?.getOrNull(index)
            ?: try {
                GraphicsEnvironment.getLocalGraphicsEnvironment().defaultScreenDevice
            } catch (_: Exception) {
                null
            }
        return if (device == null) primaryScreen() else screenRectOf(device)
    }

    /** Top-centre of the selected monitor for a window of [size]. */
    fun islandTopCenter(size: DpSize): DpOffset {
        val screen = selectedScreen()
        return DpOffset(
            x = screen.left + (screen.width - size.width) / 2f,
            y = screen.top,
        )
    }

    private fun readStored(): Int =
        try {
            persistence.int(KEY_ISLAND_MONITOR, 0)
        } catch (_: Exception) {
            0
        }
}
