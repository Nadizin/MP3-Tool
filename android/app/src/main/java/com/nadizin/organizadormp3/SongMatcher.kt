package com.nadizin.organizadormp3

import java.io.File
import java.text.Normalizer
import kotlin.math.max
import kotlin.math.min

enum class SpacingMode(val label: String) {
    DAYS("Dias (padrão)"),
    HOURS("Horas"),
    SECONDS("Segundos (5s)")
}

data class LocalAudioFile(
    val file: File,
    val fileName: String,
    val stem: String,
    val normFull: String,
    val normNoTrackNum: String,
    val normTitlePart: String?
)

data class MatchRow(
    val playlistIndex: Int,
    val ytTitle: String,
    val ytArtist: String,
    val matchedFile: LocalAudioFile?,
    val score: Double,
    val plannedTimeMillis: Long?,
    val appliedOk: Boolean? = null,
    val applyError: String? = null
)

data class PatternSummary(
    val ytPattern: String,
    val folderPattern: String,
    val totalYt: Int,
    val totalFiles: Int,
    val matchedCount: Int,
    val unmatchedCount: Int
)

data class AnalysisResult(
    val rows: List<MatchRow>,
    val summary: PatternSummary
)

object SongMatcher {
    private val AUDIO_EXTS = setOf("mp3", "m4a", "flac", "ogg", "opus", "wav", "aac", "wma")
    private val RE_YT_ID = Regex("""\s*[\[\(][A-Za-z0-9_-]{11}[\]\)]\s*$""")
    private val RE_TRACK_NUM = Regex("""^\s*(?:\[\d{1,3}\]|\d{1,3})\s*[-._)]\s*""")
    private val RE_NOISE = Regex(
        """[\(\[](official\s*(music\s*)?(video|audio|lyric\s*video|visualizer)|audio\s*oficial|clipe\s*oficial|video\s*oficial|lyrics?|letra|visualizer|hd|4k|hq|explicit|clean|remastered(\s*\d{4})?)[\)\]]""",
        RegexOption.IGNORE_CASE
    )
    private val RE_DIACRITICS = Regex("""\p{InCombiningDiacriticalMarks}+""")
    private val RE_NON_ALNUM = Regex("""[^a-z0-9]+""")

    fun normalizeBasic(input: String): String {
        val decomposed = Normalizer.normalize(input, Normalizer.Form.NFD)
        val ascii = RE_DIACRITICS.replace(decomposed, "")
        val noId = RE_YT_ID.replace(ascii, " ")
        val noNoise = RE_NOISE.replace(noId, " ")
        return RE_NON_ALNUM.replace(noNoise.lowercase(), " ").trim()
    }

    private fun stripTrackNumber(input: String): String = RE_TRACK_NUM.replace(input, "")

    private fun splitArtistTitle(input: String): Pair<String, String>? {
        val idx = input.indexOf(" - ")
        if (idx <= 0) return null
        val a = input.substring(0, idx).trim()
        val t = input.substring(idx + 3).trim()
        return if (a.isNotEmpty() && t.isNotEmpty()) a to t else null
    }

    fun scanAudioFolder(folder: File): List<LocalAudioFile> {
        if (!folder.isDirectory) {
            throw IllegalArgumentException("A pasta não existe ou não é acessível: ${folder.absolutePath}")
        }
        val list = folder.listFiles() ?: throw IllegalStateException("Sem permissão para listar ${folder.absolutePath}")
        return list.filter { it.isFile && it.extension.lowercase() in AUDIO_EXTS }
            .sortedBy { it.name.lowercase() }
            .map { file ->
                val stem = file.nameWithoutExtension
                val noNum = stripTrackNumber(stem)
                LocalAudioFile(
                    file = file,
                    fileName = file.name,
                    stem = stem,
                    normFull = normalizeBasic(stem),
                    normNoTrackNum = normalizeBasic(noNum),
                    normTitlePart = splitArtistTitle(noNum)?.second?.let { normalizeBasic(it) }
                )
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

    private fun tokenJaccard(a: String, b: String): Double {
        val setA = a.split(' ').filter { it.isNotEmpty() }.toSet()
        val setB = b.split(' ').filter { it.isNotEmpty() }.toSet()
        if (setA.isEmpty() || setB.isEmpty()) return 0.0
        val inter = setA.intersect(setB).size.toDouble()
        val union = setA.union(setB).size.toDouble()
        return inter / union
    }

    private fun pairSimilarity(a: String, b: String): Double {
        if (a.isEmpty() || b.isEmpty()) return 0.0
        if (a == b) return 1.0
        val lev = normalizedLevenshtein(a, b)
        val tok = tokenJaccard(a, b)
        return (lev * 0.65) + (tok * 0.35)
    }

    private fun computeScore(track: PlaylistTrack, file: LocalAudioFile): Double {
        val ytNorm = normalizeBasic(track.title)
        val ytWithArtist = if (track.artist.isNotEmpty()) {
            normalizeBasic("${track.artist} ${track.title}")
        } else null
        val ytTitlePart = splitArtistTitle(track.title)?.second?.let { normalizeBasic(it) }

        var best = max(
            pairSimilarity(ytNorm, file.normFull),
            pairSimilarity(ytNorm, file.normNoTrackNum)
        )
        if (ytWithArtist != null) {
            best = max(best, pairSimilarity(ytWithArtist, file.normFull))
            best = max(best, pairSimilarity(ytWithArtist, file.normNoTrackNum))
        }
        if (file.normTitlePart != null) {
            best = max(best, pairSimilarity(ytNorm, file.normTitlePart) * 0.94)
        }
        if (ytTitlePart != null) {
            best = max(best, pairSimilarity(ytTitlePart, file.normNoTrackNum) * 0.94)
            if (file.normTitlePart != null) {
                best = max(best, pairSimilarity(ytTitlePart, file.normTitlePart) * 0.92)
            }
        }
        return best
    }

    fun analyzeMatches(
        tracks: List<PlaylistTrack>,
        files: List<LocalAudioFile>,
        cutoff: Double,
        spacing: SpacingMode,
        reverseOrder: Boolean
    ): AnalysisResult {
        data class Cand(val ti: Int, val fi: Int, val score: Double)
        val candidates = mutableListOf<Cand>()
        for (ti in tracks.indices) {
            for (fi in files.indices) {
                val s = computeScore(tracks[ti], files[fi])
                if (s >= cutoff) candidates.add(Cand(ti, fi, s))
            }
        }
        candidates.sortWith(compareByDescending<Cand> { it.score }.thenBy { it.ti })

        val usedTrack = BooleanArray(tracks.size)
        val usedFile = BooleanArray(files.size)
        val matched = arrayOfNulls<Pair<Int, Double>>(tracks.size)

        for (c in candidates) {
            if (!usedTrack[c.ti] && !usedFile[c.fi]) {
                usedTrack[c.ti] = true
                usedFile[c.fi] = true
                matched[c.ti] = c.fi to c.score
            }
        }

        val now = System.currentTimeMillis()
        val total = tracks.size
        var matchedCount = 0
        val rows = tracks.mapIndexed { i, track ->
            val offset = if (reverseOrder) (total - 1 - i).coerceAtLeast(0) else i
            val deltaMs = when (spacing) {
                SpacingMode.DAYS -> offset.toLong() * 24L * 60L * 60L * 1000L
                SpacingMode.HOURS -> offset.toLong() * 60L * 60L * 1000L
                SpacingMode.SECONDS -> offset.toLong() * 5L * 1000L
            }
            val m = matched[i]
            if (m != null) {
                matchedCount++
                MatchRow(
                    playlistIndex = track.index,
                    ytTitle = track.title,
                    ytArtist = track.artist,
                    matchedFile = files[m.first],
                    score = m.second,
                    plannedTimeMillis = now - deltaMs
                )
            } else {
                MatchRow(
                    playlistIndex = track.index,
                    ytTitle = track.title,
                    ytArtist = track.artist,
                    matchedFile = null,
                    score = 0.0,
                    plannedTimeMillis = null
                )
            }
        }

        val ytHasDash = tracks.count { splitArtistTitle(it.title) != null }
        val ytPattern = if (ytHasDash * 2 >= tracks.size) "Artista - Música" else "Título da Música"
        val fHasNum = files.count { RE_TRACK_NUM.containsMatchIn(it.stem) }
        val fHasDash = files.count { it.normTitlePart != null }
        val folderParts = buildList {
            if (files.isNotEmpty()) {
                if (fHasNum * 2 >= files.size) add("Nº Faixa")
                if (fHasDash * 2 >= files.size) add("Artista - Música") else add("Título da Música")
            }
        }
        val folderPattern = if (folderParts.isEmpty()) "Nenhum arquivo" else folderParts.joinToString(" + ")

        return AnalysisResult(
            rows = rows,
            summary = PatternSummary(
                ytPattern = ytPattern,
                folderPattern = folderPattern,
                totalYt = tracks.size,
                totalFiles = files.size,
                matchedCount = matchedCount,
                unmatchedCount = tracks.size - matchedCount
            )
        )
    }

    fun applyTimestamps(rows: List<MatchRow>): Triple<List<MatchRow>, Int, Int> {
        var adjusted = 0
        var errors = 0
        val updated = rows.map { row ->
            val file = row.matchedFile?.file
            val ts = row.plannedTimeMillis
            if (file != null && ts != null) {
                val ok = try {
                    file.setLastModified(ts)
                } catch (_: Exception) {
                    false
                }
                if (ok) {
                    adjusted++
                    row.copy(appliedOk = true)
                } else {
                    errors++
                    row.copy(appliedOk = false, applyError = "Sem permissão para alterar data")
                }
            } else {
                row
            }
        }
        return Triple(updated, adjusted, errors)
    }
}
