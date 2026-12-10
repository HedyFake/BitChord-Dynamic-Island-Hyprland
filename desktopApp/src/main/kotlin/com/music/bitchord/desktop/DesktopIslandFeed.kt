package com.music.bitchord.desktop

import com.music.bitchord.data.lyrics.LyricLine
import com.music.bitchord.data.model.Song
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * Application-level feed for the Dynamic Island.
 *
 * The island Window lives outside the main window composition, so its inputs
 * cannot be collected there: the main window stops recomposing once it is
 * hidden, which used to freeze the island lyric, title, artist and artwork.
 * The player state is published into this feed from the application level in
 * Main.kt (see DesktopAppLevelEffects), and the island reads it from there, so
 * the island keeps following the player while the main window is hidden.
 */
internal object DesktopIslandFeed {
    private val _playback = MutableStateFlow(DesktopPlaybackState())
    val playback: StateFlow<DesktopPlaybackState> = _playback.asStateFlow()

    private val _lyricLines = MutableStateFlow<List<LyricLine>?>(null)
    val lyricLines: StateFlow<List<LyricLine>?> = _lyricLines.asStateFlow()

    private val _enabled = MutableStateFlow(false)
    val enabled: StateFlow<Boolean> = _enabled.asStateFlow()

    private val _queue = MutableStateFlow<List<Song>>(emptyList())
    val queue: StateFlow<List<Song>> = _queue.asStateFlow()

    private val _queueIndex = MutableStateFlow(0)
    val queueIndex: StateFlow<Int> = _queueIndex.asStateFlow()

    /** Whether the island shows the lyric line; the chat button in the strip toggles it. */
    private val _lyricsVisible = MutableStateFlow(true)
    val lyricsVisible: StateFlow<Boolean> = _lyricsVisible.asStateFlow()

    var onTogglePlayPause: () -> Unit = {}
    var onNext: () -> Unit = {}
    var onPrevious: () -> Unit = {}
    var onPlayQueueIndex: (Int) -> Unit = {}

    fun publishPlayback(state: DesktopPlaybackState) {
        _playback.value = state
    }

    fun publishLyricLines(lines: List<LyricLine>?) {
        _lyricLines.value = lines
    }

    fun publishEnabled(enabled: Boolean) {
        _enabled.value = enabled
    }

    fun publishQueue(songs: List<Song>, index: Int) {
        _queue.value = songs
        _queueIndex.value = index
    }

    fun toggleLyricsVisible() {
        _lyricsVisible.value = !_lyricsVisible.value
    }
}
