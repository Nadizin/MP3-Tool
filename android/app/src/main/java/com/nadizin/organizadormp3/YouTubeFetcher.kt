package com.nadizin.organizadormp3

import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.io.OutputStreamWriter
import java.net.HttpURLConnection
import java.net.URL

data class PlaylistTrack(
    val index: Int,
    val title: String,
    val artist: String
)

data class PlaylistResult(
    val playlistTitle: String,
    val tracks: List<PlaylistTrack>
)

object YouTubeFetcher {
    private const val USER_AGENT =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36"

    fun extractPlaylistId(input: String): String? {
        val trimmed = input.trim()
        if (trimmed.isEmpty()) return null
        if (!trimmed.contains("/") && !trimmed.contains("?") && !trimmed.contains(" ")) {
            return trimmed
        }
        val regex = Regex("[?&]list=([A-Za-z0-9_-]+)")
        return regex.find(trimmed)?.groupValues?.getOrNull(1)
    }

    fun fetchPlaylist(urlOrId: String): PlaylistResult {
        val listId = extractPlaylistId(urlOrId)
            ?: throw IllegalArgumentException("URL ou ID de playlist inválido. Use um link com ?list=...")

        val pageUrl = "https://www.youtube.com/playlist?list=$listId"
        val html = httpGet(pageUrl)

        val dataMatch = Regex("""var ytInitialData = (\{.*?\});</script>""").find(html)
            ?: throw IllegalStateException("Não foi possível extrair dados da playlist. Verifique se ela é pública ou não-listada.")

        val initialData = JSONObject(dataMatch.groupValues[1])
        val playlistTitle = extractPlaylistTitle(initialData) ?: listId
        val apiKey = Regex(""""INNERTUBE_API_KEY":"([^"]+)"""").find(html)?.groupValues?.getOrNull(1)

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
            throw IllegalStateException("Nenhuma música encontrada na playlist (ela pode estar vazia ou privada).")
        }

        val indexed = tracks.mapIndexed { idx, t -> t.copy(index = idx + 1) }
        return PlaylistResult(playlistTitle = playlistTitle, tracks = indexed)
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

    private fun cleanChannelName(raw: String): String {
        val trimmed = raw.trim()
        return when {
            trimmed.endsWith(" - Topic") -> trimmed.removeSuffix(" - Topic").trim()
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
                            tracks.add(PlaylistTrack(0, title, artist))
                        }
                    }
                    return null
                }

                val pv = node.optJSONObject("playlistVideoRenderer")
                if (pv != null) {
                    val titleObj = pv.optJSONObject("title")
                    val title = (titleObj?.optJSONArray("runs")?.optJSONObject(0)?.optString("text")
                        ?: titleObj?.optString("simpleText")).orEmpty().trim()
                    val artist = pv.optJSONObject("shortBylineText")
                        ?.optJSONArray("runs")
                        ?.optJSONObject(0)
                        ?.optString("text")
                        ?.let { cleanChannelName(it) }
                        .orEmpty()

                    if (title.isNotEmpty() && title != "[Private video]" && title != "[Deleted video]") {
                        tracks.add(PlaylistTrack(0, title, artist))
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
