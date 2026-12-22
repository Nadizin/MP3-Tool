package com.nadizin.mp3tool

import android.graphics.BitmapFactory
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import java.nio.ByteBuffer

enum class AndroidHealthStatus { OK, WARNING, CORRUPTED }

data class AndroidHealthEntry(
    val file: File,
    val fileName: String,
    val sizeBytes: Long,
    val durationMs: Long?,
    val status: AndroidHealthStatus,
    val issues: List<String>,
    val isDuplicate: Boolean = false
)

data class AndroidHealthReport(
    val folder: File,
    val total: Int,
    val okCount: Int,
    val warningCount: Int,
    val corruptedCount: Int,
    val duplicateCount: Int,
    val entries: List<AndroidHealthEntry>
)

object AudioHealthChecker {
    suspend fun scanFolder(
        folder: File,
        onProgress: (done: Int, total: Int) -> Unit
    ): AndroidHealthReport = withContext(Dispatchers.IO) {
        if (!folder.isDirectory) {
            throw IllegalArgumentException("Pasta inválida ou sem acesso.")
        }
        val files = folder.listFiles()
            ?.filter { it.isFile && it.extension.lowercase() in SongMatcher.AUDIO_EXTS }
            ?.sortedBy { it.name.lowercase() }
            .orEmpty()

        val total = files.size
        onProgress(0, total)
        val entries = ArrayList<AndroidHealthEntry>(total)

        for ((idx, file) in files.withIndex()) {
            entries.add(checkFile(file))
            if (idx == total - 1 || (idx + 1) % 3 == 0) {
                onProgress(idx + 1, total)
            }
        }

        // Detecta possíveis duplicados por nome normalizado ou mesmo tamanho (>0)
        val normSeen = HashMap<String, Int>()
        val sizeSeen = HashMap<Long, Int>()
        val dupSet = HashSet<Int>()
        entries.forEachIndexed { i, e ->
            val norm = SongMatcher.normalizeBasic(e.file.nameWithoutExtension)
            if (norm.length >= 4) {
                val prev = normSeen.put(norm, i)
                if (prev != null) { dupSet.add(prev); dupSet.add(i) }
            }
            if (e.sizeBytes > 10_000L) {
                val prev = sizeSeen.put(e.sizeBytes, i)
                if (prev != null) { dupSet.add(prev); dupSet.add(i) }
            }
        }

        val finalEntries = entries.mapIndexed { i, e ->
            if (i in dupSet) {
                e.copy(
                    isDuplicate = true,
                    issues = e.issues + "Possível duplicado",
                    status = if (e.status == AndroidHealthStatus.OK) AndroidHealthStatus.WARNING else e.status
                )
            } else {
                e
            }
        }.sortedBy {
            when (it.status) {
                AndroidHealthStatus.CORRUPTED -> 0
                AndroidHealthStatus.WARNING -> 1
                AndroidHealthStatus.OK -> 2
            }
        }

        AndroidHealthReport(
            folder = folder,
            total = finalEntries.size,
            okCount = finalEntries.count { it.status == AndroidHealthStatus.OK },
            warningCount = finalEntries.count { it.status == AndroidHealthStatus.WARNING },
            corruptedCount = finalEntries.count { it.status == AndroidHealthStatus.CORRUPTED },
            duplicateCount = finalEntries.count { it.isDuplicate },
            entries = finalEntries
        )
    }

    private fun checkFile(file: File): AndroidHealthEntry {
        val size = file.length()
        val issues = mutableListOf<String>()
        var corrupted = false
        var durationMs: Long? = null

        if (size == 0L) {
            return AndroidHealthEntry(
                file = file,
                fileName = file.name,
                sizeBytes = 0L,
                durationMs = null,
                status = AndroidHealthStatus.CORRUPTED,
                issues = listOf("Arquivo vazio (0 bytes)")
            )
        }
        if (size < 2048L) {
            issues.add("Arquivo muito pequeno (< 2 KB)")
            corrupted = true
        }

        // Checagem de metadados e capa (MediaMetadataRetriever)
        val mmr = MediaMetadataRetriever()
        try {
            mmr.setDataSource(file.absolutePath)
            durationMs = mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull()
            val title = mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_TITLE)
            val artist = mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_ARTIST)
            if (file.extension.equals("mp3", ignoreCase = true) && (title.isNullOrBlank() || artist.isNullOrBlank())) {
                issues.add("Sem tags (título/artista)")
            }
            val pic = mmr.embeddedPicture
            if (file.extension.equals("mp3", ignoreCase = true)) {
                if (pic == null) {
                    issues.add("Sem capa embutida")
                } else {
                    val opts = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                    BitmapFactory.decodeByteArray(pic, 0, pic.size, opts)
                    if (opts.outWidth > 0 && opts.outHeight > 0) {
                        val ratio = opts.outWidth.toFloat() / opts.outHeight.toFloat()
                        if (ratio !in 0.90f..1.12f) {
                            issues.add("Capa não quadrada (${opts.outWidth}x${opts.outHeight})")
                        }
                    }
                }
            }
        } catch (_: Exception) {
            issues.add("Falha ao ler metadados")
            corrupted = true
        } finally {
            runCatching { mmr.release() }
        }

        // Checagem estrutural de faixa de áudio + leitura de amostras (início/meio/fim)
        val extractor = MediaExtractor()
        try {
            extractor.setDataSource(file.absolutePath)
            var audioTrack = -1
            for (i in 0 until extractor.trackCount) {
                val mime = extractor.getTrackFormat(i).getString(MediaFormat.KEY_MIME).orEmpty()
                if (mime.startsWith("audio/")) {
                    audioTrack = i
                    break
                }
            }
            if (audioTrack < 0) {
                issues.add("Sem faixa de áudio válida")
                corrupted = true
            } else {
                extractor.selectTrack(audioTrack)
                val buf = ByteBuffer.allocate(32 * 1024)
                val firstRead = extractor.readSampleData(buf, 0)
                if (firstRead <= 0) {
                    issues.add("Sem dados de áudio")
                    corrupted = true
                } else if (durationMs != null && durationMs > 4000L) {
                    // Checa se arquivo não está truncado no meio
                    buf.clear()
                    extractor.seekTo((durationMs * 1000L) / 2L, MediaExtractor.SEEK_TO_CLOSEST_SYNC)
                    if (extractor.readSampleData(buf, 0) <= 0) {
                        issues.add("Possivelmente truncado no meio")
                        corrupted = true
                    }
                }
            }
        } catch (_: Exception) {
            issues.add("Stream de áudio corrompido")
            corrupted = true
        } finally {
            runCatching { extractor.release() }
        }

        val status = when {
            corrupted -> AndroidHealthStatus.CORRUPTED
            issues.isNotEmpty() -> AndroidHealthStatus.WARNING
            else -> AndroidHealthStatus.OK
        }
        return AndroidHealthEntry(file, file.name, size, durationMs, status, issues)
    }

    suspend fun quarantineCorrupted(entries: List<AndroidHealthEntry>, baseFolder: File): Pair<Int, Int> =
        withContext(Dispatchers.IO) {
            val qDir = File(baseFolder, "_Corrompidos")
            if (!qDir.exists()) qDir.mkdirs()
            var moved = 0
            var errors = 0
            for (e in entries) {
                if (e.status != AndroidHealthStatus.CORRUPTED) continue
                val dest = File(qDir, e.file.name)
                val ok = try {
                    e.file.renameTo(dest) || (e.file.copyTo(dest, overwrite = true).exists() && e.file.delete())
                } catch (_: Exception) {
                    false
                }
                if (ok) moved++ else errors++
            }
            moved to errors
        }
}
