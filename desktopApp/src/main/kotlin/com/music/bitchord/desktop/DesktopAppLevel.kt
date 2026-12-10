package com.music.bitchord.desktop

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import com.music.bitchord.data.model.durationMillis
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.withTimeoutOrNull

/**
 * The playback engine, held at the application level.
 *
 * The engine is created by the main window composition, but it keeps playing after
 * that composition stops: its own scope is what drives the audio. Holding the
 * instance here lets the application-level effects below reach it while the main
 * window is hidden in the tray.
 */
internal object DesktopPlaybackEngineHolder {
    private val _engine = MutableStateFlow<DesktopPlaybackEngine?>(null)
    val engine: StateFlow<DesktopPlaybackEngine?> = _engine.asStateFlow()

    val current: DesktopPlaybackEngine? get() = _engine.value

    /** Registers the engine the main window created, and puts it in step with the held volume. */
    fun register(engine: DesktopPlaybackEngine) {
        if (_engine.value === engine) return
        _engine.value = engine
        engine.setVolume(DesktopPlayerHost.volume.level.value)
    }
}

/**
 * Effects that live for as long as the application runs in the tray, whether or not
 * the main window is composing. They are launched from the application scope in
 * Main.kt, never from inside the main window, so hiding the window cannot stop them.
 *
 * That is the whole point: the island volume slider, the lyric search and the lyric
 * switch on a track change used to be driven by effects inside the main window, so
 * they only ran while that window was open. The player state, the volume and the
 * lyrics are now all driven from here.
 */
@Composable
internal fun DesktopAppLevelEffects() {
    // Volume: whatever the island or the main window slider holds, applied to the
    // player engine for as long as the application lives.
    LaunchedEffect(Unit) {
        DesktopPlayerHost.volume.level.collect { level ->
            DesktopPlaybackEngineHolder.current?.setVolume(level)
        }
    }
    // A (new) engine starts at the level the island and the main window hold.
    LaunchedEffect(Unit) {
        DesktopPlaybackEngineHolder.engine.filterNotNull().collect { engine ->
            engine.setVolume(DesktopPlayerHost.volume.level.value)
        }
    }
    // Playback state, published from the application level so the island keeps
    // following the player while the main window is hidden.
    LaunchedEffect(Unit) {
        DesktopPlaybackEngineHolder.engine.filterNotNull().flatMapLatest { engine -> engine.state }
            .collect { state -> DesktopIslandFeed.publishPlayback(state) }
    }
    // Lyrics, searched from the application level: a track change resets the old
    // song lyrics at once and looks the new song lyrics up, with no window open.
    LaunchedEffect(Unit) {
        var lastVideoId: String? = null
        DesktopPlaybackEngineHolder.engine.filterNotNull().flatMapLatest { engine -> engine.state }
            .collect { state ->
                val song = state.song
                if (song == null) {
                    lastVideoId = null
                    DesktopIslandFeed.publishLyricLines(emptyList())
                    return@collect
                }
                val videoId = song.videoId
                if (videoId == lastVideoId) return@collect
                lastVideoId = videoId
                // The old song lyrics go away at once: the island must never show the
                // previous track lines for the new track. Until the new lyrics are
                // loaded the island falls back to the song title, as it does when
                // there are no synced lyrics at all.
                DesktopIslandFeed.publishLyricLines(emptyList())
                val engine = DesktopPlaybackEngineHolder.current ?: return@collect
                // Wait for a duration before looking the lyrics up, the same way the
                // main window waits for a length; give up if the track changes.
                val withDuration = withTimeoutOrNull(15_000) {
                    engine.state.first { it.song?.videoId != videoId || it.durationMs > 0L }
                } ?: return@collect
                if (withDuration.song?.videoId != videoId) return@collect
                val length = withDuration.durationMs.takeIf { it > 0L } ?: song.durationMillis()
                if (length <= 0L) return@collect
                val result = DesktopLyricsClient.lookup(song, length)
                if (DesktopIslandFeed.playback.value.song?.videoId != videoId) return@collect
                result.fold(
                    onSuccess = { DesktopIslandFeed.publishLyricLines(it.lines) },
                    onFailure = { DesktopIslandFeed.publishLyricLines(emptyList()) },
                )
            }
    }
}
