package com.nadizin.mp3tool

import android.content.Context
import com.yausername.youtubedl_android.YoutubeDL
import com.yausername.youtubedl_android.YoutubeDLRequest
import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.io.OutputStreamWriter
import java.net.HttpURLConnection
import java.net.URL

data class PlaylistTrack(
    val index: Int,
    val videoId: String,
    val url: String,
    val title: String,
    val artist: String,
    val durationText: String? = null
)

data class PlaylistResult(
    val playlistTitle: String,
    val tracks: List<PlaylistTrack>,
    val engineUsed: String = "Nativo",
    val isSingleVideo: Boolean = false
)

object YouTubeFetcher {
    private const val USER_AGENT =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36"

    private val RE_LIST_ID = Regex("[?&]list=([A-Za-z0-9_-]+)")
    private val RE_VIDEO_ID_PARAM = Regex("[?&]v=([A-Za-z0-9_-]{11})")
    private val RE_SHORT_VIDEO = Regex("""(?:youtu\.be/|youtube\.com/(?:shorts|embed|live)/)([A-Za-z0-9_-]{11})""")
    private val RE_BARE_VIDEO = Regex("^[A-Za-z0-9_-]{11}$")
    private val RE_API_KEY = Regex(""""INNERTUBE_API_KEY":"([^"]+)"""")

    fun extractPlaylistId(input: String): String? {
        val trimmed = input.trim()
        if (trimmed.isEmpty()) return null
        RE_LIST_ID.find(trimmed)?.groupValues?.getOrNull(1)?.let { return it }
        if (!trimmed.contains("/") &&
            !trimmed.contains("?") &&
            !trimmed.contains(" ") &&
            !RE_BARE_VIDEO.matches(trimmed) &&
            trimmed.length >= 12
        ) {
            return trimmed
        }
        return null
    }

    fun extractVideoId(input: String): String? {
        val trimmed = input.trim()
        if (trimmed.isEmpty()) return null
        if (RE_BARE_VIDEO.matches(trimmed)) return trimmed
        RE_VIDEO_ID_PARAM.find(trimmed)?.groupValues?.getOrNull(1)?.let { return it }
        return RE_SHORT_VIDEO.find(trimmed)?.groupValues?.getOrNull(1)
    }

    /**
     * Busca playlist ou vídeo único usando o motor nativo rápido (sem regex backtracking).
     * Caso falhe e o contexto seja fornecido, cai automaticamente para o yt-dlp embutido.
     */
    suspend fun fetchSmart(urlOrId: String, context: Context? = null, forceYtDlp: Boolean = false): PlaylistResult {
        val trimmed = urlOrId.trim()
        if (trimmed.isEmpty()) {
            throw IllegalArgumentException("Cole um link de playlist ou música do YouTube.")
        }

        val listId = extractPlaylistId(trimmed)
        val videoId = if (listId == null) extractVideoId(trimmed) else null

        val normalizedUrl = when {
            listId != null -> "https://www.youtube.com/playlist?list=$listId"
            videoId != null -> "https://www.youtube.com/watch?v=$videoId"
            else -> trimmed
        }

        if (forceYtDlp && context != null) {
            return fetchViaYtDlp(context, normalizedUrl)
        }

        return try {
            when {
                listId != null -> fetchPlaylistNative(listId)
                videoId != null -> fetchSingleVideoNative(videoId)
                else -> {
                    if (context != null && (trimmed.startsWith("http://") || trimmed.startsWith("https://"))) {
                        fetchViaYtDlp(context, trimmed)
                    } else {
                        throw IllegalArgumentException("Link inválido. Use uma URL de playlist (?list=...) ou vídeo.")
                    }
                }
            }
        } catch (nativeErr: Exception) {
            if (context != null) {
                try {
                    fetchViaYtDlp(context, normalizedUrl)
                } catch (ytdlpErr: Exception) {
                    throw IllegalStateException(
                        "Falha ao carregar. Nativo: ${nativeErr.message} | yt-dlp: ${ytdlpErr.message}"
                    )
                }
            } else {
                throw nativeErr
            }
        }
    }

    /**
     * Extração O(n) linear de `ytInitialData` sem backtracking de Regex (evita travar/ANR!).
     */
    private fun extractYtInitialData(html: String): String? {
        val markers = listOf(
            "var ytInitialData = ",
            "window[\"ytInitialData\"] = ",
            "ytInitialData = "
        )
        for (marker in markers) {
            val pos = html.indexOf(marker)
            if (pos < 0) continue
            val start = pos + marker.length
            if (start >= html.length || html[start] != '{') continue
            val end = html.indexOf(";</script>", startIndex = start)
                .takeIf { it > start }
                ?: html.indexOf(";\n", startIndex = start).takeIf { it > start }
                ?: continue
            return html.substring(start, end)
        }
        return null
    }

    private fun fetchSingleVideoNative(videoId: String): PlaylistResult {
        val oembedUrl = "https://www.youtube.com/oembed?url=https://www.youtube.com/watch?v=$videoId&format=json"
        val json = JSONObject(httpGet(oembedUrl))
        val title = json.optString("title").trim()
        if (title.isEmpty()) {
            throw IllegalStateException("Não foi possível obter informações do vídeo.")
        }
        val artist = cleanChannelName(json.optString("author_name"))
        val track = PlaylistTrack(
            index = 1,
            videoId = videoId,
            url = "https://www.youtube.com/watch?v=$videoId",
            title = title,
            artist = artist
        )
        return PlaylistResult(
            playlistTitle = title,
            tracks = listOf(track),
            engineUsed = "Nativo",
            isSingleVideo = true
        )
    }

    private fun fetchPlaylistNative(listId: String): PlaylistResult {
        val pageUrl = "https://www.youtube.com/playlist?list=$listId"
        val html = httpGet(pageUrl)

        val jsonStr = extractYtInitialData(html)
            ?: throw IllegalStateException("Não foi possível extrair dados da playlist (pública ou não-listada).")

        val initialData = JSONObject(jsonStr)
        val playlistTitle = extractPlaylistTitle(initialData) ?: listId
        val apiKey = RE_API_KEY.find(html)?.groupValues?.getOrNull(1)

        val tracks = mutableListOf<PlaylistTrack>()
        var continuation: String? = extractItemsRecursive(initialData, tracks)

        var pages = 0
        while (continuation != null && apiKey != null && pages < 50) {
            pages++
            val browseUrl = "https://www.youtube.com/youtubei/v1/browse?key=$apiKey"
            val body = JSONObject().apply {
                put("context", JSONObject().apply {
                    put("client", JSONObject().apply {
                        put("clientName", "WEB")
                        put("clientVersion", "2.20260101.00.00")
                    })
                })
                put("continuation", continuation)
            }
            val respText = httpPostJson(browseUrl, body.toString()) ?: break
            val pageJson = JSONObject(respText)
            continuation = extractItemsRecursive(pageJson, tracks)
        }

        if (tracks.isEmpty()) {
            throw IllegalStateException("Nenhuma música encontrada na playlist (pode estar vazia ou privada).")
        }

        val indexed = tracks.mapIndexed { idx, t -> t.copy(index = idx + 1) }
        return PlaylistResult(playlistTitle = playlistTitle, tracks = indexed, engineUsed = "Nativo")
    }

    private suspend fun fetchViaYtDlp(context: Context, url: String): PlaylistResult {
        val ok = MP3ToolApp.ensureEnginesInitialized(context)
        if (!ok) {
            throw IllegalStateException(MP3ToolApp.initError ?: "Motor yt-dlp indisponível.")
        }
        val req = YoutubeDLRequest(url).apply {
            addOption("--flat-playlist")
            addOption("-J")
            addOption("--no-warnings")
        }
        val resp = YoutubeDL.getInstance().execute(req)
        val json = JSONObject(resp.out)

        val entries = json.optJSONArray("entries")
        if (entries != null) {
            val plTitle = json.optString("title").ifBlank { "Playlist YouTube" }
            val tracks = mutableListOf<PlaylistTrack>()
            for (i in 0 until entries.length()) {
                val entry = entries.optJSONObject(i) ?: continue
                parseYtDlpEntry(entry, tracks.size + 1)?.let { tracks.add(it) }
            }
            if (tracks.isEmpty()) {
                throw IllegalStateException("Nenhuma música retornada pelo yt-dlp.")
            }
            return PlaylistResult(plTitle, tracks, engineUsed = "yt-dlp")
        }

        val single = parseYtDlpEntry(json, 1)
            ?: throw IllegalStateException("Não foi possível interpretar o vídeo via yt-dlp.")
        return PlaylistResult(single.title, listOf(single), engineUsed = "yt-dlp", isSingleVideo = true)
    }

    private fun parseYtDlpEntry(entry: JSONObject, index: Int): PlaylistTrack? {
        val title = entry.optString("title").trim()
        if (title.isEmpty() || title == "[Private video]" || title == "[Deleted video]") return null
        val vid = entry.optString("id").trim()
        val rawUrl = entry.optString("webpage_url").ifBlank { entry.optString("url") }.trim()
        val url = when {
            rawUrl.startsWith("http") -> rawUrl
            vid.isNotEmpty() -> "https://www.youtube.com/watch?v=$vid"
            else -> ""
        }
        val artist = cleanChannelName(
            entry.optString("artist")
                .ifBlank { entry.optString("uploader") }
                .ifBlank { entry.optString("channel") }
        )
        val durSecs = if (entry.has("duration") && !entry.isNull("duration")) {
            entry.optDouble("duration", -1.0).toLong().takeIf { it > 0 }
        } else null
        return PlaylistTrack(
            index = index,
            videoId = vid,
            url = url,
            title = title,
            artist = artist,
            durationText = durSecs?.let { formatDuration(it) }
        )
    }

    private fun formatDuration(secs: Long): String {
        val m = secs / 60
        val s = secs % 60
        return "%d:%02d".format(m, s)
    }

    private fun extractPlaylistTitle(data: JSONObject): String? {
        return data.optJSONObject("metadata")
            ?.optJSONObject("playlistMetadataRenderer")
            ?.optString("title")
            ?.takeIf { it.isNotBlank() }
            ?: data.optJSONObject("header")
                ?.optJSONObject("pageHeaderRenderer")
                ?.optString("pageTitle")
                ?.takeIf { it.isNotBlank() }
    }

    fun cleanChannelName(raw: String): String {
        val trimmed = raw.trim()
        return when {
            trimmed.endsWith(" - Topic", ignoreCase = true) -> trimmed.dropLast(8).trim()
            trimmed.endsWith("VEVO") -> trimmed.removeSuffix("VEVO").trim()
            else -> trimmed
        }
    }

    private fun extractItemsRecursive(node: Any?, tracks: MutableList<PlaylistTrack>): String? {
        var continuation: String? = null
        when (node) {
            is JSONObject -> {
                val lockup = node.optJSONObject("lockupViewModel")
                if (lockup != null) {
                    val vid = lockup.optString("contentId").trim()
                    val meta = lockup.optJSONObject("metadata")?.optJSONObject("lockupMetadataViewModel")
                    if (meta != null) {
                        val title = meta.optJSONObject("title")?.optString("content")?.trim().orEmpty()
                        val artist = meta.optJSONObject("metadata")
                            ?.optJSONObject("contentMetadataViewModel")
                            ?.optJSONArray("metadataRows")
                            ?.optJSONObject(0)
                            ?.optJSONArray("metadataParts")
                            ?.optJSONObject(0)
                            ?.optJSONObject("text")
                            ?.optString("content")
                            ?.let { cleanChannelName(it) }
                            .orEmpty()

                        if (title.isNotEmpty() && title != "[Private video]" && title != "[Deleted video]") {
                            val url = if (vid.isNotEmpty()) "https://www.youtube.com/watch?v=$vid" else ""
                            tracks.add(PlaylistTrack(0, vid, url, title, artist))
                        }
                    }
                    return null
                }

                val pv = node.optJSONObject("playlistVideoRenderer")
                if (pv != null) {
                    val vid = pv.optString("videoId").trim()
                    val titleObj = pv.optJSONObject("title")
                    val title = (titleObj?.optJSONArray("runs")?.optJSONObject(0)?.optString("text")
                        ?: titleObj?.optString("simpleText")).orEmpty().trim()
                    val artist = pv.optJSONObject("shortBylineText")
                        ?.optJSONArray("runs")
                        ?.optJSONObject(0)
                        ?.optString("text")
                        ?.let { cleanChannelName(it) }
                        .orEmpty()
                    val durText = pv.optJSONObject("lengthText")
                        ?.optString("simpleText")
                        ?.takeIf { it.isNotBlank() }

                    if (title.isNotEmpty() && title != "[Private video]" && title != "[Deleted video]") {
                        val url = if (vid.isNotEmpty()) "https://www.youtube.com/watch?v=$vid" else ""
                        tracks.add(PlaylistTrack(0, vid, url, title, artist, durText))
                    }
                    return null
                }

                val civ = node.optJSONObject("continuationItemViewModel")
                if (civ != null) {
                    return civ.optJSONObject("continuationCommand")
                        ?.optJSONObject("innertubeCommand")
                        ?.optJSONObject("continuationCommand")
                        ?.optString("token")
                        ?.takeIf { it.isNotBlank() }
                }

                val cir = node.optJSONObject("continuationItemRenderer")
                if (cir != null) {
                    return cir.optJSONObject("continuationEndpoint")
                        ?.optJSONObject("continuationCommand")
                        ?.optString("token")
                        ?.takeIf { it.isNotBlank() }
                }

                val keys = node.keys()
                while (keys.hasNext()) {
                    val key = keys.next()
                    val found = extractItemsRecursive(node.opt(key), tracks)
                    if (continuation == null && found != null) {
                        continuation = found
                    }
                }
            }

            is JSONArray -> {
                for (i in 0 until node.length()) {
                    val found = extractItemsRecursive(node.opt(i), tracks)
                    if (continuation == null && found != null) {
                        continuation = found
                    }
                }
            }
        }
        return continuation
    }

    private fun httpGet(urlStr: String): String {
        val conn = (URL(urlStr).openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            connectTimeout = 15000
            readTimeout = 20000
            setRequestProperty("User-Agent", USER_AGENT)
            setRequestProperty("Accept-Language", "en-US,en;q=0.9,pt-BR;q=0.8")
        }
        try {
            val code = conn.responseCode
            if (code !in 200..299) {
                throw IllegalStateException("YouTube retornou HTTP $code")
            }
            return BufferedReader(InputStreamReader(conn.inputStream, Charsets.UTF_8)).use {
                it.readText()
            }
        } finally {
            conn.disconnect()
        }
    }

    private fun httpPostJson(urlStr: String, jsonBody: String): String? {
        val conn = (URL(urlStr).openConnection() as HttpURLConnection).apply {
            requestMethod = "POST"
            doOutput = true
            connectTimeout = 15000
            readTimeout = 20000
            setRequestProperty("User-Agent", USER_AGENT)
            setRequestProperty("Content-Type", "application/json; charset=UTF-8")
        }
        return try {
            OutputStreamWriter(conn.outputStream, Charsets.UTF_8).use { it.write(jsonBody) }
            if (conn.responseCode !in 200..299) return null
            BufferedReader(InputStreamReader(conn.inputStream, Charsets.UTF_8)).use {
                it.readText()
            }
        } finally {
            conn.disconnect()
        }
    }
}
