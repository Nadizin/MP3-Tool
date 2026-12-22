package com.nadizin.mp3tool

import android.content.Context
import android.media.MediaScannerConnection
import com.mpatric.mp3agic.ID3v23Tag
import com.mpatric.mp3agic.Mp3File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.BufferedReader
import java.io.File
import java.io.InputStreamReader
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import kotlin.math.max
import kotlin.math.min

enum class EnrichFilterMode { MISSING_ONLY, ALL_MP3 }

data class CurrentMp3Meta(
    val title: String,
    val artist: String,
    val album: String,
    val year: String,
    val genre: String,
    val track: String,
    val hasCover: Boolean
) {
    val isMissingAnything: Boolean
        get() = title.isBlank() || artist.isBlank() || album.isBlank() || !hasCover

    fun missingSummary(): String {
        val miss = buildList {
            if (title.isBlank()) add("título")
            if (artist.isBlank()) add("artista")
            if (album.isBlank()) add("álbum")
            if (!hasCover) add("capa")
        }
        return if (miss.isEmpty()) "Completo" else "Falta: ${miss.joinToString(", ")}"
    }
}

data class FoundMp3Meta(
    val title: String,
    val artist: String,
    val album: String,
    val year: String?,
    val genre: String?,
    val track: String?,
    val coverUrl: String?,
    val source: String,
    val confidence: Double
)

data class EnrichUiItem(
    val file: File,
    val fileName: String,
    val current: CurrentMp3Meta,
    val found: FoundMp3Meta?,
    val selected: Boolean,
    val appliedOk: Boolean? = null,
    val applyError: String? = null
)

object MetadataEnricher {
    @Volatile
    var cancelRequested: Boolean = false

    private fun readCurrent(file: File): CurrentMp3Meta {
        return try {
            val mp3 = Mp3File(file)
            val v2 = mp3.id3v2Tag
            val v1 = mp3.id3v1Tag
            CurrentMp3Meta(
                title = (v2?.title ?: v1?.title).orEmpty().trim(),
                artist = (v2?.artist ?: v1?.artist).orEmpty().trim(),
                album = (v2?.album ?: v1?.album).orEmpty().trim(),
                year = (v2?.year ?: v1?.year).orEmpty().trim(),
                genre = (v2?.genreDescription ?: v1?.genreDescription).orEmpty().trim(),
                track = (v2?.track ?: v1?.track).orEmpty().trim(),
                hasCover = v2?.albumImage != null
            )
        } catch (_: Exception) {
            CurrentMp3Meta("", "", "", "", "", "", hasCover = false)
        }
    }

    private fun normalizedLevenshtein(a: String, b: String): Double {
        if (a == b) return 1.0
        val maxLen = max(a.length, b.length)
        if (maxLen == 0) return 1.0
        val dp = IntArray(b.length + 1) { it }
        for (i in 1..a.length) {
            var prev = i - 1
            dp[0] = i
            for (j in 1..b.length) {
                val tmp = dp[j]
                val cost = if (a[i - 1] == b[j - 1]) 0 else 1
                dp[j] = min(min(dp[j] + 1, dp[j - 1] + 1), prev + cost)
                prev = tmp
            }
        }
        return 1.0 - (dp[b.length].toDouble() / maxLen)
    }

    private fun scoreCandidate(queryNorm: String, artist: String, title: String): Double {
        if (queryNorm.isEmpty()) return 0.5
        val s1 = normalizedLevenshtein(queryNorm, SongMatcher.normalizeBasic("$artist $title"))
        val s2 = normalizedLevenshtein(queryNorm, SongMatcher.normalizeBasic("$title $artist"))
        val s3 = normalizedLevenshtein(queryNorm, SongMatcher.normalizeBasic(title)) * 0.90
        return max(s1, max(s2, s3))
    }

    private fun httpGetText(urlStr: String): String? {
        val conn = (URL(urlStr).openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            connectTimeout = 10000
            readTimeout = 10000
            setRequestProperty("User-Agent", "MP3Tool/2.1")
        }
        return try {
            if (conn.responseCode !in 200..299) return null
            BufferedReader(InputStreamReader(conn.inputStream, Charsets.UTF_8)).use { it.readText() }
        } catch (_: Exception) {
            null
        } finally {
            conn.disconnect()
        }
    }

    private fun httpGetBytes(urlStr: String): ByteArray? {
        val conn = (URL(urlStr).openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            connectTimeout = 12000
            readTimeout = 15000
            setRequestProperty("User-Agent", "MP3Tool/2.1")
        }
        return try {
            if (conn.responseCode !in 200..299) return null
            conn.inputStream.use { it.readBytes() }
        } catch (_: Exception) {
            null
        } finally {
            conn.disconnect()
        }
    }

    private fun searchItunes(query: String): FoundMp3Meta? {
        val enc = URLEncoder.encode(query, "UTF-8")
        val body = httpGetText("https://itunes.apple.com/search?term=$enc&media=music&entity=song&limit=5")
            ?: return null
        val arr = runCatching { JSONObject(body).optJSONArray("results") }.getOrNull() ?: return null
        val qNorm = SongMatcher.normalizeBasic(query)
        var best: FoundMp3Meta? = null
        for (i in 0 until arr.length()) {
            val r = arr.optJSONObject(i) ?: continue
            val title = r.optString("trackName").trim()
            val artist = r.optString("artistName").trim()
            if (title.isEmpty() || artist.isEmpty()) continue
            val album = r.optString("collectionName").trim()
            val year = r.optString("releaseDate").take(4).takeIf { it.length == 4 && it.all(Char::isDigit) }
            val genre = r.optString("primaryGenreName").trim().takeIf { it.isNotEmpty() }
            val trackNum = r.optInt("trackNumber", 0).takeIf { it > 0 }
            val trackCount = r.optInt("trackCount", 0).takeIf { it > 0 }
            val trackStr = when {
                trackNum != null && trackCount != null -> "$trackNum/$trackCount"
                trackNum != null -> "$trackNum"
                else -> null
            }
            val cover = r.optString("artworkUrl100").takeIf { it.isNotBlank() }?.replace("100x100bb", "600x600bb")
            val conf = scoreCandidate(qNorm, artist, title)
            val cand = FoundMp3Meta(title, artist, album, year, genre, trackStr, cover, "iTunes", conf)
            if (best == null || cand.confidence > best.confidence) best = cand
        }
        return best
    }

    private fun searchDeezer(query: String): FoundMp3Meta? {
        val enc = URLEncoder.encode(query, "UTF-8")
        val body = httpGetText("https://api.deezer.com/search?q=$enc&limit=5") ?: return null
        val arr = runCatching { JSONObject(body).optJSONArray("data") }.getOrNull() ?: return null
        val qNorm = SongMatcher.normalizeBasic(query)
        var best: FoundMp3Meta? = null
        for (i in 0 until arr.length()) {
            val r = arr.optJSONObject(i) ?: continue
            val title = r.optString("title").trim()
            val artist = r.optJSONObject("artist")?.optString("name").orEmpty().trim()
            if (title.isEmpty() || artist.isEmpty()) continue
            val albumObj = r.optJSONObject("album")
            val album = albumObj?.optString("title").orEmpty().trim()
            val cover = albumObj?.optString("cover_big")?.takeIf { it.isNotBlank() }
                ?: albumObj?.optString("cover_xl")?.takeIf { it.isNotBlank() }
            val conf = scoreCandidate(qNorm, artist, title)
            val cand = FoundMp3Meta(title, artist, album, null, null, null, cover, "Deezer", conf)
            if (best == null || cand.confidence > best.confidence) best = cand
        }
        return best
    }

    private fun fallbackFromFileName(stem: String): FoundMp3Meta? {
        val cleaned = SongMatcher.cleanDisplayTitle(stem.replace(Regex("""^\s*\d{1,3}\s*[-._)]\s*"""), ""))
        if (cleaned.isEmpty()) return null
        val split = SongMatcher.splitArtistTitle(cleaned)
        return if (split != null) {
            FoundMp3Meta(
                title = SongMatcher.cleanDisplayTitle(split.second),
                artist = YouTubeFetcher.cleanChannelName(split.first),
                album = "",
                year = null,
                genre = null,
                track = null,
                coverUrl = null,
                source = "Arquivo",
                confidence = 0.45
            )
        } else {
            FoundMp3Meta(cleaned, "", "", null, null, null, null, "Arquivo", 0.40)
        }
    }

    suspend fun scanAndFetch(
        folder: File,
        mode: EnrichFilterMode,
        onProgress: (done: Int, total: Int, name: String) -> Unit
    ): List<EnrichUiItem> = withContext(Dispatchers.IO) {
        cancelRequested = false
        if (!folder.isDirectory) throw IllegalArgumentException("Pasta inválida ou inacessível.")

        val mp3Files = folder.listFiles()
            ?.filter { it.isFile && it.extension.equals("mp3", ignoreCase = true) }
            ?.sortedBy { it.name.lowercase() }
            .orEmpty()

        val eligible = mp3Files.mapNotNull { file ->
            val current = readCurrent(file)
            if (mode == EnrichFilterMode.MISSING_ONLY && !current.isMissingAnything) null
            else file to current
        }

        val total = eligible.size
        if (total == 0) return@withContext emptyList()

        val out = ArrayList<EnrichUiItem>(total)
        for ((idx, pair) in eligible.withIndex()) {
            if (cancelRequested) break
            val (file, current) = pair
            onProgress(idx, total, file.name)

            val stem = file.nameWithoutExtension
            val query = when {
                current.artist.isNotBlank() && current.title.isNotBlank() -> "${current.artist} ${current.title}"
                else -> SongMatcher.cleanDisplayTitle(stem.replace(Regex("""^\s*\d{1,3}\s*[-._)]\s*"""), ""))
            }

            val itunes = searchItunes(query)
            val found = if (itunes != null && itunes.confidence >= 0.65) {
                itunes
            } else {
                val deezer = searchDeezer(query)
                listOfNotNull(itunes, deezer).maxByOrNull { it.confidence }
                    ?: fallbackFromFileName(stem)
            }

            val selected = found != null && found.confidence >= 0.65 && found.source != "Arquivo"
            out.add(EnrichUiItem(file, file.name, current, found, selected))
            onProgress(idx + 1, total, file.name)
        }
        out
    }

    suspend fun applySelected(
        context: Context,
        items: List<EnrichUiItem>,
        embedCover: Boolean,
        overwrite: Boolean,
        onProgress: (done: Int, total: Int) -> Unit
    ): Triple<List<EnrichUiItem>, Int, Int> = withContext(Dispatchers.IO) {
        cancelRequested = false
        val targets = items.mapIndexedNotNull { idx, it -> if (it.selected && it.found != null) idx else null }
        val total = targets.size
        val mutable = items.toMutableList()
        var updated = 0
        var errors = 0
        val modifiedPaths = mutableListOf<String>()

        for ((pos, idx) in targets.withIndex()) {
            if (cancelRequested) break
            val item = mutable[idx]
            val meta = item.found ?: continue
            val file = item.file
            val origMtime = file.lastModified()
            val tmpFile = File(file.parentFile, "${file.name}.mp3tool_tmp")

            try {
                val mp3 = Mp3File(file)
                val oldTag = mp3.id3v2Tag
                val newTag = ID3v23Tag().apply {
                    // Copia valores antigos primeiro
                    title = oldTag?.title
                    artist = oldTag?.artist
                    album = oldTag?.album
                    year = oldTag?.year
                    genreDescription = oldTag?.genreDescription
                    track = oldTag?.track
                    val oldPic = oldTag?.albumImage
                    val oldMime = oldTag?.albumImageMimeType
                    if (oldPic != null && !oldMime.isNullOrBlank()) {
                        setAlbumImage(oldPic, oldMime)
                    }

                    if (meta.title.isNotBlank() && (overwrite || title.isNullOrBlank())) title = meta.title
                    if (meta.artist.isNotBlank() && (overwrite || artist.isNullOrBlank())) artist = meta.artist
                    if (meta.album.isNotBlank() && (overwrite || album.isNullOrBlank())) album = meta.album
                    if (!meta.year.isNullOrBlank() && (overwrite || year.isNullOrBlank())) year = meta.year
                    if (!meta.genre.isNullOrBlank() && (overwrite || genreDescription.isNullOrBlank())) {
                        genreDescription = meta.genre
                    }
                    if (!meta.track.isNullOrBlank() && (overwrite || track.isNullOrBlank())) track = meta.track

                    if (embedCover && !meta.coverUrl.isNullOrBlank() && (overwrite || oldPic == null)) {
                        val imgBytes = httpGetBytes(meta.coverUrl)
                        if (imgBytes != null && imgBytes.isNotEmpty()) {
                            setAlbumImage(imgBytes, "image/jpeg")
                        }
                    }
                }

                mp3.id3v2Tag = newTag
                mp3.save(tmpFile.absolutePath)

                // Substitui o arquivo original com segurança (mp3agic não salva no mesmo path)
                if (tmpFile.exists() && tmpFile.length() > 0) {
                    val replaced = if (file.delete()) tmpFile.renameTo(file) else false
                    if (!replaced) {
                        tmpFile.copyTo(file, overwrite = true)
                        tmpFile.delete()
                    }
                    if (origMtime > 0) runCatching { file.setLastModified(origMtime) }
                    modifiedPaths.add(file.absolutePath)
                    updated++
                    mutable[idx] = item.copy(appliedOk = true, selected = false)
                } else {
                    throw IllegalStateException("Falha ao salvar arquivo temporário")
                }
            } catch (e: Exception) {
                tmpFile.delete()
                errors++
                mutable[idx] = item.copy(appliedOk = false, applyError = e.message ?: "Erro ao gravar tags")
            }
            onProgress(pos + 1, total)
        }

        if (modifiedPaths.isNotEmpty()) {
            runCatching {
                MediaScannerConnection.scanFile(
                    context.applicationContext,
                    modifiedPaths.toTypedArray(),
                    null,
                    null
                )
            }
        }

        Triple(mutable, updated, errors)
    }
}
