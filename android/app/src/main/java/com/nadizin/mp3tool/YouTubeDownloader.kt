package com.nadizin.mp3tool

import android.content.Context
import android.media.MediaScannerConnection
import com.yausername.youtubedl_android.YoutubeDL
import com.yausername.youtubedl_android.YoutubeDLRequest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import java.util.UUID

sealed class TrackDlStatus {
    data object Queued : TrackDlStatus()
    data class Downloading(val progress: Float) : TrackDlStatus()
    data object Done : TrackDlStatus()
    data class Skipped(val reason: String) : TrackDlStatus()
    data class Failed(val error: String) : TrackDlStatus()
}

data class DownloadConfig(
    val destFolder: File,
    val qualityKbps: String = "320K",
    val cropCoverSquare: Boolean = true,
    val cleanTitle: Boolean = true,
    val autoOrganizeDates: Boolean = true,
    val skipExisting: Boolean = true
)

object YouTubeDownloader {
    @Volatile
    private var activeProcessId: String? = null

    @Volatile
    private var cancelRequested: Boolean = false

    fun requestCancel() {
        cancelRequested = true
        val pid = activeProcessId
        if (pid != null) {
            runCatching {
                YoutubeDL.getInstance().destroyProcessById(pid)
            }
        }
    }

    suspend fun downloadQueue(
        context: Context,
        tracks: List<PlaylistTrack>,
        config: DownloadConfig,
        onStatus: (indexInQueue: Int, status: TrackDlStatus) -> Unit
    ): Triple<Int, Int, Int> = withContext(Dispatchers.IO) {
        cancelRequested = false
        var done = 0
        var skipped = 0
        var failed = 0

        if (!config.destFolder.exists()) {
            config.destFolder.mkdirs()
        }

        val ready = MP3ToolApp.ensureEnginesInitialized(context)
        if (!ready) {
            val err = MP3ToolApp.initError ?: "Motor yt-dlp indisponível"
            tracks.indices.forEach { onStatus(it, TrackDlStatus.Failed(err)) }
            return@withContext Triple(0, 0, tracks.size)
        }

        val downloadedFiles = mutableListOf<Pair<Int, File>>()

        for ((pos, track) in tracks.withIndex()) {
            if (cancelRequested) break

            val targetUrl = track.url.ifBlank {
                if (track.videoId.isNotBlank()) "https://www.youtube.com/watch?v=${track.videoId}" else ""
            }
            if (targetUrl.isEmpty()) {
                failed++
                onStatus(pos, TrackDlStatus.Failed("URL inválida"))
                continue
            }

            val displayTitle = if (config.cleanTitle) {
                val cleaned = SongMatcher.cleanDisplayTitle(track.title)
                if (SongMatcher.splitArtistTitle(cleaned) == null && track.artist.isNotBlank()) {
                    "${YouTubeFetcher.cleanChannelName(track.artist)} - $cleaned"
                } else {
                    cleaned
                }
            } else {
                track.title
            }
            val safeName = SongMatcher.sanitizeFileName(displayTitle)
            val expectedOut = File(config.destFolder, "$safeName.mp3")

            if (config.skipExisting && expectedOut.exists()) {
                skipped++
                onStatus(pos, TrackDlStatus.Skipped("Já existe"))
                continue
            }

            onStatus(pos, TrackDlStatus.Downloading(0f))
            val pid = "mp3tool_${UUID.randomUUID()}"
            activeProcessId = pid

            val req = YoutubeDLRequest(targetUrl).apply {
                addOption("--no-playlist")
                addOption("--no-warnings")
                addOption("-x")
                addOption("--audio-format", "mp3")
                addOption("--audio-quality", config.qualityKbps)
                addOption("--embed-thumbnail")
                addOption("--convert-thumbnails", "jpg")
                addOption("--embed-metadata")
                addOption("--add-metadata")
                addOption("--ppa", "Metadata+ffmpeg_o:-id3v2_version 3")
                if (config.cropCoverSquare) {
                    // Escala e corta no centro para 1:1 (800x800) sem bugs de escape de vírgula
                    addOption(
                        "--ppa",
                        "ThumbnailsConvertor+ffmpeg_o:-c:v mjpeg -vf scale=800:800:force_original_aspect_ratio=increase,crop=800:800 -q:v 2"
                    )
                }
                addOption("-o", File(config.destFolder, "$safeName.%(ext)s").absolutePath)
            }

            try {
                YoutubeDL.getInstance().execute(req, pid) { progress, _, _ ->
                    val p = (progress / 100f).coerceIn(0f, 1f)
                    onStatus(pos, TrackDlStatus.Downloading(p))
                }
                if (cancelRequested) {
                    expectedOut.delete()
                    break
                }
                done++
                downloadedFiles.add(track.index to expectedOut)
                onStatus(pos, TrackDlStatus.Done)
            } catch (e: Exception) {
                if (cancelRequested) break
                failed++
                val msg = e.message?.lines()?.lastOrNull { it.isNotBlank() } ?: "Erro no download"
                onStatus(pos, TrackDlStatus.Failed(msg))
            } finally {
                activeProcessId = null
            }
        }

        // Organiza datas de modificação na ordem da playlist se solicitado
        if (config.autoOrganizeDates && downloadedFiles.isNotEmpty()) {
            val now = System.currentTimeMillis()
            val dayMs = 24L * 60L * 60L * 1000L
            for ((plIdx, f) in downloadedFiles) {
                if (f.exists()) {
                    val ts = now - (plIdx - 1).coerceAtLeast(0).toLong() * dayMs
                    runCatching { f.setLastModified(ts) }
                }
            }
        }

        // Notifica o MediaScanner do Android para as novas músicas aparecerem nos players
        if (downloadedFiles.isNotEmpty()) {
            val paths = downloadedFiles.mapNotNull { it.second.takeIf(File::exists)?.absolutePath }.toTypedArray()
            if (paths.isNotEmpty()) {
                runCatching {
                    MediaScannerConnection.scanFile(context.applicationContext, paths, null, null)
                }
            }
        }

        Triple(done, skipped, failed)
    }
}
