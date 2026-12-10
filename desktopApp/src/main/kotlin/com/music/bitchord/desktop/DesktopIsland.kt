package com.music.bitchord.desktop

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.MusicNote
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.SkipNext
import androidx.compose.material.icons.filled.SkipPrevious
import androidx.compose.material.icons.filled.VolumeDown
import androidx.compose.material.icons.filled.VolumeOff
import androidx.compose.material.icons.filled.VolumeUp
import androidx.compose.material.icons.rounded.ChatBubbleOutline
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Headphones
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.WindowState
import com.music.bitchord.data.lyrics.LyricLine
import kotlin.math.roundToInt

private const val ISLAND_WINDOW_TITLE = "BitChord - Mode Poni"

/** The island window, pill on top and room for a dropdown panel below it. */
internal val ISLAND_WINDOW_SIZE = DpSize(424.dp, 200.dp)
internal val ISLAND_WINDOW_SIZE_DROPDOWN = DpSize(424.dp, 480.dp)
/** The standby pill never changes size. */
internal val STANDBY_PILL_WIDTH = 300.dp
internal val STANDBY_PILL_HEIGHT = 28.dp
internal val STANDBY_PILL_HEIGHT_TWO_LINES = 44.dp
/** The expanded card: 400dp wide, its height hugging its content. */
internal val EXPANDED_PILL_WIDTH = 400.dp
internal val EXPANDED_PILL_HEIGHT = 136.dp
internal val EXPANDED_PILL_HEIGHT_NO_LYRICS = 128.dp
internal val PILL_TOP_OFFSET = 8.dp
internal val PILL_CORNER_RADIUS = 24.dp

private enum class IslandDropdown { OUTPUT, QUEUE }

/**
 * The Dynamic Island: a pill floating at the top of the selected monitor.
 *
 * At rest it is the standby pill: a music note and the current lyric line, or the
 * song title when there is no synced lyric. Hovering expands it into the card: cover,
 * title, artist and lyric line with the transport buttons, a progress row with times,
 * and a strip with the volume slider and the output, lyrics and queue buttons. The
 * strip buttons open panels below the pill. Clicking the pill opens the main window.
 */
@Composable
internal fun DesktopIsland(
    playback: DesktopPlaybackState,
    lyricLines: List<LyricLine>,
    onTogglePlayPause: () -> Unit,
    onNext: () -> Unit,
    onPrevious: () -> Unit,
    windowState: WindowState,
) {
    val song = playback.song
    // Volume from the host own level, so the pill and the main window slider always
    // read the same state.
    val volume by DesktopPlayerHost.volume.level.collectAsState()
    val lyricsVisible by DesktopIslandFeed.lyricsVisible.collectAsState()
    val currentLyric = remember(lyricLines, playback.positionMs) {
        val index = lyricLines.indexOfLast { it.timeMs <= playback.positionMs }
        lyricLines.getOrNull(index)?.text?.takeIf { it.isNotBlank() }
    }
    val showLyricLine = lyricsVisible && currentLyric != null
    val interactionSource = remember { MutableInteractionSource() }
    val isHovered by interactionSource.collectIsHoveredAsState()
    var dropdown by remember { mutableStateOf<IslandDropdown?>(null) }
    val expanded = isHovered || dropdown != null
    val pillWidth by animateDpAsState(
        targetValue = if (expanded) EXPANDED_PILL_WIDTH else STANDBY_PILL_WIDTH,
        animationSpec = tween(340),
        label = "islandWidth",
    )
    var lyricLineCount by remember { mutableStateOf(1) }
    val pillHeight by animateDpAsState(
        targetValue = if (expanded) {
            if (showLyricLine) EXPANDED_PILL_HEIGHT else EXPANDED_PILL_HEIGHT_NO_LYRICS
        } else if (lyricLineCount > 1) {
            STANDBY_PILL_HEIGHT_TWO_LINES
        } else {
            STANDBY_PILL_HEIGHT
        },
        animationSpec = tween(340),
        label = "islandHeight",
    )
    val progress = if (playback.durationMs > 0) {
        (playback.positionMs.toFloat() / playback.durationMs).coerceIn(0f, 1f)
    } else {
        0f
    }
    val onVolumeLevelChange: (Float) -> Unit = { level ->
        val clamped = level.coerceIn(0f, 1f)
        // Write to the host as well as its level: the main window onVolumeChange
        // replacement only updates its own state, and its SideEffect may not run
        // while that window is hidden. The application-level applier in Main.kt
        // takes the level from here either way.
        DesktopPlayerHost.volume.set(clamped)
        DesktopPlayerHost.volumeLevel.value = clamped
    }

    Window(
        onCloseRequest = {},
        title = ISLAND_WINDOW_TITLE,
        state = windowState,
        undecorated = true,
        transparent = true,
        resizable = false,
        alwaysOnTop = true,
    ) {
        // Hidden from Alt-Tab: it is a pill, not a window.
        LaunchedEffect(Unit) { DesktopWindowsFrame.setToolWindow(ISLAND_WINDOW_TITLE) }
        // Room for the dropdown panel below the pill while one is open.
        LaunchedEffect(dropdown) {
            windowState.size = if (dropdown == null) ISLAND_WINDOW_SIZE else ISLAND_WINDOW_SIZE_DROPDOWN
        }
        val scrimInteractionSource = remember { MutableInteractionSource() }
        Box(
            Modifier.fillMaxSize().clickable(
                interactionSource = scrimInteractionSource,
                indication = null,
                enabled = dropdown != null,
            ) { dropdown = null },
        ) {
            Column(
                Modifier.align(Alignment.TopCenter).padding(top = PILL_TOP_OFFSET).hoverable(interactionSource),
            ) {
                val pillInteractionSource = remember { MutableInteractionSource() }
                Box(
                    Modifier.width(pillWidth).height(pillHeight)
                        .clip(RoundedCornerShape(PILL_CORNER_RADIUS))
                        .background(Color.Black.copy(alpha = 0.9f))
                        .clickable(
                            interactionSource = pillInteractionSource,
                            indication = null,
                        ) { DesktopWindowVisibility.show() },
                    contentAlignment = Alignment.Center,
                ) {
                    if (expanded) {
                        Column(
                            Modifier.fillMaxSize().padding(horizontal = 12.dp, vertical = 10.dp),
                        ) {
                            // Cover, title, artist, lyric line, and the transport buttons.
                            Row(
                                Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                DesktopArtwork(
                                    song?.thumbnailUrl,
                                    Modifier.size(40.dp).clip(RoundedCornerShape(8.dp)),
                                )
                                Column(
                                    Modifier.weight(1f).padding(start = 10.dp),
                                ) {
                                    Text(
                                        song?.title ?: "",
                                        color = Color.White,
                                        fontSize = 13.sp,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    Text(
                                        song?.artist ?: "",
                                        color = Color.White.copy(alpha = 0.7f),
                                        fontSize = 11.sp,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    if (showLyricLine) {
                                        Text(
                                            currentLyric ?: "",
                                            color = Color.White.copy(alpha = 0.9f),
                                            fontSize = 11.sp,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                    }
                                }
                                IconButton(onClick = onPrevious, modifier = Modifier.size(32.dp)) {
                                    Icon(Icons.Default.SkipPrevious, "Sebelumnya", tint = Color.White, modifier = Modifier.size(20.dp))
                                }
                                IconButton(onClick = onTogglePlayPause, modifier = Modifier.size(32.dp)) {
                                    Icon(
                                        if (playback.isPlaying) Icons.Default.Pause else Icons.Default.PlayArrow,
                                        if (playback.isPlaying) "Jeda" else "Putar",
                                        tint = Color.White,
                                        modifier = Modifier.size(22.dp),
                                    )
                                }
                                IconButton(onClick = onNext, modifier = Modifier.size(32.dp)) {
                                    Icon(Icons.Default.SkipNext, "Berikutnya", tint = Color.White, modifier = Modifier.size(20.dp))
                                }
                            }
                            Spacer(Modifier.height(6.dp))
                            // Progress with times.
                            Row(
                                Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(
                                    formatTime(playback.positionMs),
                                    color = Color.White.copy(alpha = 0.7f),
                                    fontSize = 10.sp,
                                )
                                Spacer(Modifier.width(6.dp))
                                Box(
                                    Modifier.weight(1f).height(3.dp)
                                        .clip(RoundedCornerShape(1.5.dp))
                                        .background(Color.White.copy(alpha = 0.25f)),
                                ) {
                                    Box(
                                        Modifier.fillMaxWidth(progress).height(3.dp)
                                            .background(Color.White),
                                    )
                                }
                                Spacer(Modifier.width(6.dp))
                                Text(
                                    formatTime(playback.durationMs),
                                    color = Color.White.copy(alpha = 0.7f),
                                    fontSize = 10.sp,
                                )
                            }
                            Spacer(Modifier.height(5.dp))
                            // The strip sits tight under the progress, behind a thin divider.
                            Box(
                                Modifier.fillMaxWidth().height(1.dp)
                                    .background(Color(0xFF1D1F24)),
                            )
                            Row(
                                Modifier.fillMaxWidth().padding(top = 4.dp, bottom = 4.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                val volumeIcon = when {
                                    volume <= 0f -> Icons.Default.VolumeOff
                                    volume < 0.5f -> Icons.Default.VolumeDown
                                    else -> Icons.Default.VolumeUp
                                }
                                Icon(volumeIcon, "Volume", tint = Color.White, modifier = Modifier.size(18.dp))
                                Spacer(Modifier.width(8.dp))
                                IslandVolumeSlider(
                                    level = volume,
                                    onLevelChange = onVolumeLevelChange,
                                    modifier = Modifier.weight(1f),
                                )
                                Spacer(Modifier.width(10.dp))
                                IconButton(
                                    onClick = { dropdown = if (dropdown == IslandDropdown.OUTPUT) null else IslandDropdown.OUTPUT },
                                    modifier = Modifier.size(32.dp),
                                ) {
                                    Icon(Icons.Rounded.Headphones, "Output audio", tint = Color(0xFFC9CCD1), modifier = Modifier.size(19.dp))
                                }
                                IconButton(
                                    onClick = { DesktopIslandFeed.toggleLyricsVisible() },
                                    modifier = Modifier.size(32.dp),
                                ) {
                                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                                        Icon(Icons.Rounded.ChatBubbleOutline, "Lirik", tint = Color(0xFFC9CCD1), modifier = Modifier.size(19.dp))
                                        Spacer(Modifier.height(2.dp))
                                        Box(
                                            Modifier.size(5.dp).clip(CircleShape)
                                                .background(if (lyricsVisible) Color(0xFFE9C46A) else Color.Transparent),
                                        )
                                    }
                                }
                                IconButton(
                                    onClick = { dropdown = if (dropdown == IslandDropdown.QUEUE) null else IslandDropdown.QUEUE },
                                    modifier = Modifier.size(32.dp),
                                ) {
                                    QueueListIcon(Modifier.size(19.dp))
                                }
                            }
                        }
                    } else {
                        // Standby: a music note and the current lyric line,
                        // or the song title when there is no synced lyric.
                        Row(
                            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(Icons.Default.MusicNote, null, tint = Color.White, modifier = Modifier.size(16.dp))
                            val standbyText = (if (lyricsVisible) currentLyric else null) ?: song?.title
                            if (standbyText != null) {
                                Box(
                                    Modifier.weight(1f).padding(start = 8.dp)
                                        .clip(RoundedCornerShape(8.dp)),
                                ) {
                                    AnimatedContent(
                                        targetState = standbyText,
                                        transitionSpec = {
                                            slideInVertically(tween(220)) { it } + fadeIn(tween(220)) togetherWith fadeOut(tween(150))
                                        },
                                        label = "islandLyric",
                                    ) { lyric ->
                                        Text(
                                            lyric ?: "",
                                            color = Color.White,
                                            fontSize = 12.sp,
                                            maxLines = 2,
                                            softWrap = true,
                                            overflow = TextOverflow.Ellipsis,
                                            onTextLayout = { lyricLineCount = it.lineCount },
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
                if (dropdown != null) {
                    Spacer(Modifier.height(8.dp))
                    Box(Modifier.align(Alignment.CenterHorizontally)) {
                        when (val open = dropdown) {
                            IslandDropdown.OUTPUT -> OutputDropdownPanel(onClose = { dropdown = null })
                            IslandDropdown.QUEUE -> QueueDropdownPanel(playback, onClose = { dropdown = null })
                            null -> Unit
                        }
                    }
                }
            }
        }
    }
}

/**
 * The strip volume slider: a slim 5dp track with a light fill and a small white knob,
 * dragged or tapped anywhere along its length. Not the thick Material capsule.
 */
@Composable
private fun IslandVolumeSlider(level: Float, onLevelChange: (Float) -> Unit, modifier: Modifier = Modifier) {
    var widthPx by remember { mutableStateOf(0) }
    Box(
        modifier
            .height(20.dp)
            .onSizeChanged { widthPx = it.width }
            .pointerInput(Unit) {
                awaitEachGesture {
                    val down = awaitFirstDown()
                    if (widthPx > 0) onLevelChange((down.position.x / widthPx).coerceIn(0f, 1f))
                    while (true) {
                        val event = awaitPointerEvent()
                        val change = event.changes.firstOrNull() ?: break
                        if (!change.pressed) break
                        if (widthPx > 0) onLevelChange((change.position.x / widthPx).coerceIn(0f, 1f))
                        change.consume()
                    }
                }
            },
        contentAlignment = Alignment.CenterStart,
    ) {
        Box(
            Modifier.fillMaxWidth().height(5.dp).clip(RoundedCornerShape(2.5.dp))
                .background(Color.White.copy(alpha = 0.25f)),
        )
        Box(
            Modifier.fillMaxWidth(level.coerceIn(0f, 1f)).height(5.dp)
                .clip(RoundedCornerShape(2.5.dp)).background(Color(0xFFE8E8E8)),
        )
        Box(
            Modifier.offset {
                val knobPx = 13.dp.toPx()
                val x = ((widthPx * level.coerceIn(0f, 1f)) - knobPx / 2f)
                    .coerceIn(0f, (widthPx - knobPx).coerceAtLeast(0f))
                IntOffset(x.roundToInt(), 0)
            }.size(13.dp).clip(CircleShape).background(Color.White),
        )
    }
}

/** Three horizontal lines, the third one shorter: the queue button. */
@Composable
private fun QueueListIcon(modifier: Modifier = Modifier) {
    Canvas(modifier) {
        val stroke = 2.dp.toPx()
        val color = Color(0xFFC9CCD1)
        val yTop = stroke / 2f
        val yMiddle = size.height / 2f
        val yBottom = size.height - stroke / 2f
        drawLine(color, Offset(0f, yTop), Offset(size.width, yTop), strokeWidth = stroke, cap = StrokeCap.Round)
        drawLine(color, Offset(0f, yMiddle), Offset(size.width, yMiddle), strokeWidth = stroke, cap = StrokeCap.Round)
        drawLine(color, Offset(0f, yBottom), Offset(size.width * 0.62f, yBottom), strokeWidth = stroke, cap = StrokeCap.Round)
    }
}

/** The shared shell of the dropdown panels below the pill. */
@Composable
private fun IslandDropdownPanel(header: String, content: @Composable () -> Unit) {
    Box(
        Modifier.width(330.dp)
            .clip(RoundedCornerShape(14.dp))
            .background(Color(0xFF101216))
            .border(1.dp, Color(0xFF2A2E35), RoundedCornerShape(14.dp)),
    ) {
        Column(Modifier.padding(vertical = 8.dp)) {
            Text(
                header,
                color = Color(0xFF8A8F98),
                fontSize = 10.sp,
                letterSpacing = 1.5.sp,
                modifier = Modifier.padding(horizontal = 14.dp, vertical = 6.dp),
            )
            content()
        }
    }
}

/** The audio-output panel: the devices the system offers, the active one checked. */
@Composable
private fun OutputDropdownPanel(onClose: () -> Unit) {
    val selected by DesktopAudioDevices.selected.collectAsState()
    val changes by DesktopAudioDevices.changes.collectAsState()
    val devices = remember(changes) { DesktopAudioDevices.available() }
    IslandDropdownPanel(header = "OUTPUT AUDIO") {
        LazyColumn(Modifier.heightIn(max = 280.dp)) {
            itemsIndexed(devices) { _, device ->
                Row(
                    Modifier.fillMaxWidth()
                        .clickable { DesktopAudioDevices.select(device.id); onClose() }
                        .padding(horizontal = 14.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(
                            device.name,
                            color = Color.White,
                            fontSize = 13.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        if (device.description.isNotBlank()) {
                            Text(
                                device.description,
                                color = Color.White.copy(alpha = 0.6f),
                                fontSize = 11.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                    if (device.id == selected) {
                        Icon(Icons.Rounded.Check, "Aktif", tint = Color(0xFFE9C46A), modifier = Modifier.size(18.dp))
                    }
                }
            }
        }
    }
}

/** The queue panel: the songs in the queue, the playing one marked. */
@Composable
private fun QueueDropdownPanel(playback: DesktopPlaybackState, onClose: () -> Unit) {
    val queue by DesktopIslandFeed.queue.collectAsState()
    val currentVideoId = playback.song?.videoId
    IslandDropdownPanel(header = "DAFTAR PUTAR") {
        if (queue.isEmpty()) {
            Text(
                "Antrean kosong",
                color = Color.White.copy(alpha = 0.6f),
                fontSize = 13.sp,
                modifier = Modifier.padding(horizontal = 14.dp, vertical = 10.dp),
            )
        } else {
            LazyColumn(Modifier.heightIn(max = 280.dp)) {
                itemsIndexed(queue) { index, song ->
                    val playing = song.videoId == currentVideoId
                    Row(
                        Modifier.fillMaxWidth()
                            .clickable { DesktopIslandFeed.onPlayQueueIndex(index); onClose() }
                            .padding(horizontal = 14.dp, vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text(
                                song.title,
                                color = Color.White,
                                fontSize = 13.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Text(
                                song.artist + if (playing) " · lagi diputar" else "",
                                color = Color.White.copy(alpha = 0.6f),
                                fontSize = 11.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        if (playing) {
                            Icon(Icons.Rounded.Check, "Lagi diputar", tint = Color(0xFFE9C46A), modifier = Modifier.size(18.dp))
                        }
                    }
                }
            }
        }
    }
}

private fun formatTime(ms: Long): String {
    if (ms <= 0L) return "0:00"
    val totalSeconds = ms / 1000
    return "%d:%02d".format(totalSeconds / 60, totalSeconds % 60)
}
