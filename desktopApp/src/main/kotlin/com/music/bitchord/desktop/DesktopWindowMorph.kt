package com.music.bitchord.desktop

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.toComposeImageBitmap
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.WindowPlacement
import androidx.compose.ui.window.WindowPosition
import androidx.compose.ui.window.WindowState
import androidx.compose.ui.window.rememberWindowState
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import java.awt.GraphicsEnvironment
import java.awt.Rectangle
import java.awt.RenderingHints
import java.awt.Robot
import java.awt.geom.RoundRectangle2D
import java.awt.image.BufferedImage
import kotlin.math.pow
import kotlin.math.roundToInt

/** A rectangle in dp, for the morph flight path. */
internal data class MorphRect(val x: Dp, val y: Dp, val width: Dp, val height: Dp)

/** Linear interpolation between two morph rectangles. */
internal fun MorphRect.lerpTo(other: MorphRect, progress: Float): MorphRect {
    val t = progress.coerceIn(0f, 1f)
    return MorphRect(
        x = lerpDp(x, other.x, t),
        y = lerpDp(y, other.y, t),
        width = lerpDp(width, other.width, t),
        height = lerpDp(height, other.height, t),
    )
}

internal fun lerpDp(from: Dp, to: Dp, progress: Float): Dp = from + (to - from) * progress

/** Cubic ease in-out, for the morph flight and the crossfade. */
internal fun easeInOutCubic(progress: Float): Float {
    val t = progress.coerceIn(0f, 1f)
    return if (t < 0.5f) 4f * t * t * t else 1f - (-2f * t + 2f).pow(3) / 2f
}

/** The snapshot overlay window, drawn over the morph flight. */
internal data class MorphOverlay(val image: ImageBitmap, val rect: MorphRect, val alpha: Float)

/**
 * The window <-> island morph, as a two-stage snapshot flight.
 *
 * The old morph resized the main window itself: the UI reflowed on every frame and the
 * shrink stopped at the AWT minimum size, so the window never became a pill. This morph
 * never resizes the main window. It photographs the window, hides the real window at
 * once, and flies the photograph instead: stage one shrinks the photograph in place at
 * the centre of the screen, stage two flies it from the centre to the island anchor on
 * the selected monitor, and a crossfade hands over to the real island. Clicking the
 * island runs the flight backwards: the pill photograph drops to the centre of the
 * screen, grows back to the saved window bounds, and crossfades to the real window.
 */
internal object DesktopWindowMorph {
    private const val SNAPSHOT_TITLE = "BitChord - Morph"
    private const val STAGE_ONE_MILLIS = 400L
    private const val STAGE_TWO_MILLIS = 400L
    private const val CROSSFADE_MILLIS = 150L
    private const val FRAME_MILLIS = 16L

    private var windowState: WindowState? = null
    private var scope: CoroutineScope? = null
    private var job: Job? = null
    private var savedSize: DpSize? = null
    private var savedPosition: WindowPosition? = null

    private val _overlay = MutableStateFlow<MorphOverlay?>(null)
    val overlay: StateFlow<MorphOverlay?> = _overlay.asStateFlow()

    /** While true, the island stays hidden: the snapshot is flying to or from it. */
    private val _suppressIsland = MutableStateFlow(false)
    val suppressIsland: StateFlow<Boolean> = _suppressIsland.asStateFlow()

    fun attach(state: WindowState, coroutineScope: CoroutineScope) {
        windowState = state
        scope = coroutineScope
    }

    /** Top-centre of the selected monitor for a window of [size]. */
    fun islandTopCenter(size: DpSize): DpOffset = DesktopIslandMonitor.islandTopCenter(size)

    /**
     * Starts the flight to the island, calling [onHidden] once the photograph is on its
     * way. Returns false when there is nothing to animate (island off, maximized or
     * full-screen, no window attached, or the photograph could not be taken) and the
     * caller should hide at once. A flight that is already running is left to finish.
     */
    fun hide(onHidden: () -> Unit): Boolean {
        val state = windowState ?: return false
        val coroutineScope = scope ?: return false
        if (!DesktopIslandFeed.enabled.value) return false
        if (state.placement != WindowPlacement.Floating) return false
        if (job?.isActive == true) return true
        val keepSize = savedSize ?: state.size
        val keepPosition = savedPosition ?: state.position
        job?.cancel()
        savedSize = keepSize
        savedPosition = keepPosition
        val fromSize = state.size
        val fromPosition = resolve(state.position, state.size)
        // Photograph the window before it goes away: the flight that follows shows the
        // photograph, never the live window, so nothing reflows and the AWT minimum
        // size never gets in the way.
        val bitmap = captureRect(fromPosition, fromSize) ?: return false
        val image = bitmap.toComposeImageBitmap()
        job = coroutineScope.launch {
            try {
                _suppressIsland.value = true
                // The island appears only once the photograph has landed on it.
                onHidden()
                runHideFlight(image, fromPosition, fromSize)
            } finally {
                _overlay.value = null
                _suppressIsland.value = false
            }
        }
        return true
    }

    private suspend fun runHideFlight(image: ImageBitmap, fromPosition: DpOffset, fromSize: DpSize) {
        val screen = DesktopIslandMonitor.selectedScreen()
        val centre = DpOffset(screen.left + screen.width / 2f, screen.top + screen.height / 2f)
        // Stage 1: the photograph shrinks in place at the centre of the screen.
        val shrunkSize = DpSize(
            (fromSize.width * 0.38f).coerceAtLeast(120.dp),
            (fromSize.height * 0.38f).coerceAtLeast(80.dp),
        )
        val shrunk = MorphRect(
            x = centre.x - shrunkSize.width / 2f,
            y = centre.y - shrunkSize.height / 2f,
            width = shrunkSize.width,
            height = shrunkSize.height,
        )
        animateRect(image, MorphRect(fromPosition.x, fromPosition.y, fromSize.width, fromSize.height), shrunk, STAGE_ONE_MILLIS)
        // Stage 2: the photograph flies from the centre to the island anchor.
        val island = DesktopIslandMonitor.islandTopCenter(ISLAND_WINDOW_SIZE)
        val pill = MorphRect(
            x = island.x + (ISLAND_WINDOW_SIZE.width - STANDBY_PILL_WIDTH) / 2f,
            y = island.y + PILL_TOP_OFFSET,
            width = STANDBY_PILL_WIDTH,
            height = STANDBY_PILL_HEIGHT,
        )
        animateRect(image, shrunk, pill, STAGE_TWO_MILLIS)
        // Crossfade: the real island is underneath now, so fade the photograph out.
        _suppressIsland.value = false
        animateAlpha(image, pill, CROSSFADE_MILLIS)
    }

    /**
     * Runs the flight backwards, calling [onShown] once the photograph has grown back to
     * the saved window bounds. Returns false when there is nothing to animate and the
     * caller should show the window at once.
     */
    fun show(onShown: () -> Unit): Boolean {
        val state = windowState ?: return false
        val coroutineScope = scope ?: return false
        if (!DesktopIslandFeed.enabled.value) return false
        val targetSize = savedSize ?: return false
        val targetPosition = savedPosition ?: return false
        if (job?.isActive == true) return true
        // Photograph the expanded pill before it goes away.
        val island = DesktopIslandMonitor.islandTopCenter(ISLAND_WINDOW_SIZE)
        val expandedHeight = if (DesktopIslandFeed.lyricsVisible.value) {
            EXPANDED_PILL_HEIGHT
        } else {
            EXPANDED_PILL_HEIGHT_NO_LYRICS
        }
        val pill = MorphRect(
            x = island.x + (ISLAND_WINDOW_SIZE.width - EXPANDED_PILL_WIDTH) / 2f,
            y = island.y + PILL_TOP_OFFSET,
            width = EXPANDED_PILL_WIDTH,
            height = expandedHeight,
        )
        val bitmap = captureRect(DpOffset(pill.x, pill.y), DpSize(pill.width, pill.height), PILL_CORNER_RADIUS) ?: return false
        val image = bitmap.toComposeImageBitmap()
        job = coroutineScope.launch {
            try {
                _suppressIsland.value = true
                val target = runShowFlight(image, pill, targetPosition, targetSize)
                onShown()
                animateAlpha(image, target, CROSSFADE_MILLIS)
            } finally {
                _overlay.value = null
                _suppressIsland.value = false
            }
        }
        return true
    }

    private suspend fun runShowFlight(image: ImageBitmap, pill: MorphRect, targetPosition: WindowPosition, targetSize: DpSize): MorphRect {
        val screen = DesktopIslandMonitor.selectedScreen()
        val centre = DpOffset(screen.left + screen.width / 2f, screen.top + screen.height / 2f)
        // Stage 1: the photograph drops from the island to the centre of the screen.
        val centred = MorphRect(
            x = centre.x - pill.width / 2f,
            y = centre.y - pill.height / 2f,
            width = pill.width,
            height = pill.height,
        )
        animateRect(image, pill, centred, STAGE_ONE_MILLIS)
        // Stage 2: it grows in place at the centre to the saved window bounds.
        val target = resolve(targetPosition, targetSize)
        val targetRect = MorphRect(target.x, target.y, targetSize.width, targetSize.height)
        animateRect(image, centred, targetRect, STAGE_TWO_MILLIS)
        return targetRect
    }

    /**
     * The transparent overlay window that carries the photograph through the flight.
     * It is composed at the application level in Main.kt, so it outlives the main window
     * being hidden, and follows [overlay] frame by frame.
     */
    @Composable
    fun MorphOverlayWindow() {
        val currentOverlay by overlay.collectAsState()
        val current = currentOverlay ?: return
        val state = rememberWindowState(
            position = WindowPosition.Absolute(current.rect.x, current.rect.y),
            size = DpSize(current.rect.width, current.rect.height),
        )
        LaunchedEffect(current) {
            state.position = WindowPosition.Absolute(current.rect.x, current.rect.y)
            state.size = DpSize(current.rect.width, current.rect.height)
        }
        Window(
            onCloseRequest = {},
            title = SNAPSHOT_TITLE,
            state = state,
            undecorated = true,
            transparent = true,
            resizable = false,
            alwaysOnTop = true,
        ) {
            LaunchedEffect(Unit) { DesktopWindowsFrame.setToolWindow(SNAPSHOT_TITLE) }
            Box(Modifier.fillMaxSize()) {
                Image(
                    bitmap = current.image,
                    contentDescription = null,
                    modifier = Modifier.fillMaxSize().alpha(current.alpha),
                )
            }
        }
    }

    private suspend fun animateRect(image: ImageBitmap, from: MorphRect, to: MorphRect, durationMillis: Long) {
        val startNanos = System.nanoTime()
        while (true) {
            val elapsedMillis = (System.nanoTime() - startNanos) / 1_000_000L
            val progress = (elapsedMillis.toFloat() / durationMillis).coerceIn(0f, 1f)
            _overlay.value = MorphOverlay(image, from.lerpTo(to, easeInOutCubic(progress)), 1f)
            if (progress >= 1f) break
            delay(FRAME_MILLIS)
        }
    }

    private suspend fun animateAlpha(image: ImageBitmap, rect: MorphRect, durationMillis: Long) {
        val startNanos = System.nanoTime()
        while (true) {
            val elapsedMillis = (System.nanoTime() - startNanos) / 1_000_000L
            val progress = (elapsedMillis.toFloat() / durationMillis).coerceIn(0f, 1f)
            _overlay.value = MorphOverlay(image, rect, 1f - easeInOutCubic(progress))
            if (progress >= 1f) break
            delay(FRAME_MILLIS)
        }
    }

    /** Resolves a WindowPosition to absolute dp coordinates on the selected monitor. */
    private fun resolve(position: WindowPosition, size: DpSize): DpOffset {
        return when (position) {
            is WindowPosition.Absolute -> DpOffset(position.x, position.y)
            is WindowPosition.Aligned -> {
                val screen = DesktopIslandMonitor.selectedScreen()
                val offset = position.alignment.align(
                    IntSize(size.width.value.roundToInt(), size.height.value.roundToInt()),
                    IntSize(screen.width.value.roundToInt(), screen.height.value.roundToInt()),
                    LayoutDirection.Ltr,
                )
                DpOffset(screen.left + offset.x.dp, screen.top + offset.y.dp)
            }
            is WindowPosition.PlatformDefault -> DesktopIslandMonitor.islandTopCenter(size)
        }
    }

    /**
     * Photographs a dp rectangle of the screen with AWT Robot, or null when there is
     * no screen to photograph (headless, or the rectangle is off-screen). The caller
     * falls back to hiding or showing at once, so a failed photograph never blocks.
     */
    private fun captureRect(position: DpOffset, size: DpSize, cornerRadius: Dp = 0.dp): BufferedImage? {
        if (GraphicsEnvironment.isHeadless()) return null
        val scale = scaleAt(position, size)
        val x = (position.x.value * scale).roundToInt()
        val y = (position.y.value * scale).roundToInt()
        val width = (size.width.value * scale).roundToInt()
        val height = (size.height.value * scale).roundToInt()
        if (width <= 0 || height <= 0) return null
        val screenBounds = try {
            GraphicsEnvironment.getLocalGraphicsEnvironment().screenDevices
                .map { it.defaultConfiguration.bounds }
                .reduceOrNull { a, b -> a.union(b) }
        } catch (_: Exception) {
            null
        } ?: return null
        val rect = Rectangle(x, y, width, height).intersection(screenBounds)
        if (rect.width <= 0 || rect.height <= 0) return null
        val captured = try {
            Robot().createScreenCapture(rect)
        } catch (_: Exception) {
            null
        } ?: return null
        val radiusPx = (cornerRadius.value * scale).roundToInt()
        return if (radiusPx > 0) roundCorners(captured, radiusPx) else captured
    }

    /** The scale of the screen the dp rectangle sits on, for dp to pixel conversion. */
    private fun scaleAt(position: DpOffset, size: DpSize): Float {
        val centre = DpOffset(position.x + size.width / 2f, position.y + size.height / 2f)
        val devices = try {
            GraphicsEnvironment.getLocalGraphicsEnvironment().screenDevices
        } catch (_: Exception) {
            null
        }
        val device = devices?.firstOrNull { candidate ->
            val rect = screenRectOf(candidate)
            centre.x in rect.left..(rect.left + rect.width) &&
                centre.y in rect.top..(rect.top + rect.height)
        }
        return if (device != null) screenRectOf(device).scale else DesktopIslandMonitor.selectedScreen().scale
    }

    private fun roundCorners(image: BufferedImage, radiusPx: Int): BufferedImage {
        val rounded = BufferedImage(image.width, image.height, BufferedImage.TYPE_INT_ARGB)
        val graphics = rounded.createGraphics()
        graphics.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON)
        graphics.clip = RoundRectangle2D.Float(
            0f, 0f, image.width.toFloat(), image.height.toFloat(), radiusPx * 2f, radiusPx * 2f,
        )
        graphics.drawImage(image, 0, 0, null)
        graphics.dispose()
        return rounded
    }
}
