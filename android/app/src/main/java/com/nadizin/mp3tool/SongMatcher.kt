package com.nadizin.mp3tool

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
    val normTitlePart: String?,
    val tokensFull: List<String>,
    val tokensNoNum: List<String>,
    val tokensTitle: List<String>?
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
    val AUDIO_EXTS = setOf("mp3", "m4a", "flac", "ogg", "opus", "wav", "aac", "wma")

    private val RE_YT_ID = Regex("""\s*[\[\(][A-Za-z0-9_-]{11}[\]\)]\s*$""")
    private val RE_TRACK_NUM = Regex("""^\s*(?:\[\d{1,3}\]|\d{1,3})\s*[-._)]\s*""")
    private val RE_NOISE = Regex(
        """\s*[\(\[](official\s*(music\s*)?(video|audio|lyric\s*video|visualizer)|audio\s*oficial|clipe\s*oficial|video\s*oficial|videoclipe\s*oficial|lyrics?|letra|visualizer|hd|4k|hq|explicit|clean|m/v|mv|remastered(\s*\d{4})?)[\)\]]""",
        RegexOption.IGNORE_CASE
    )
    private val RE_DIACRITICS = Regex("""\p{InCombiningDiacriticalMarks}+""")
    private val RE_NON_ALNUM = Regex("""[^a-z0-9]+""")
    private val RE_MULTI_SPACE = Regex("""\s+""")
    private val RE_INVALID_FILENAME = Regex("""[<>:"/\\|?*\x00-\x1F]""")

    fun cleanDisplayTitle(raw: String): String {
        val noId = RE_YT_ID.replace(raw, " ")
        val noNoise = RE_NOISE.replace(noId, " ").replace('|', '-')
        return RE_MULTI_SPACE.replace(noNoise.trim(), " ").trim('-', ' ')
    }

    fun sanitizeFileName(name: String): String {
        val cleaned = RE_INVALID_FILENAME.replace(name, " ")
        val collapsed = RE_MULTI_SPACE.replace(cleaned.trim(), " ").trim('.', ' ', '-')
        val limited = if (collapsed.length > 130) collapsed.substring(0, 130).trim() else collapsed
        return limited.ifEmpty { "Sem Titulo" }
    }

    fun normalizeBasic(input: String): String {
        val decomposed = Normalizer.normalize(input, Normalizer.Form.NFD)
        val ascii = RE_DIACRITICS.replace(decomposed, "")
        val noId = RE_YT_ID.replace(ascii, " ")
        val noNoise = RE_NOISE.replace(noId, " ")
        return RE_NON_ALNUM.replace(noNoise.lowercase(), " ").trim()
    }

    private fun sortedTokens(norm: String): List<String> {
        if (norm.isEmpty()) return emptyList()
        return norm.split(' ').filter { it.isNotEmpty() }.distinct().sorted()
    }

    private fun stripTrackNumber(input: String): String = RE_TRACK_NUM.replace(input, "")

    fun splitArtistTitle(input: String): Pair<String, String>? {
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
                val nf = normalizeBasic(stem)
                val nn = normalizeBasic(noNum)
                val nt = splitArtistTitle(noNum)?.second?.let { normalizeBasic(it) }
                LocalAudioFile(
                    file = file,
                    fileName = file.name,
                    stem = stem,
                    normFull = nf,
                    normNoTrackNum = nn,
                    normTitlePart = nt,
                    tokensFull = sortedTokens(nf),
                    tokensNoNum = sortedTokens(nn),
                    tokensTitle = nt?.let { sortedTokens(it) }
                )
            }
    }

    private fun tokenJaccardSorted(a: List<String>, b: List<String>): Pair<Double, Int> {
        if (a.isEmpty() || b.isEmpty()) return 0.0 to 0
        var i = 0
        var j = 0
        var inter = 0
        while (i < a.size && j < b.size) {
            val cmp = a[i].compareTo(b[j])
            when {
                cmp == 0 -> { inter++; i++; j++ }
                cmp < 0 -> i++
                else -> j++
            }
        }
        val union = a.size + b.size - inter
        return (inter.toDouble() / union.toDouble()) to inter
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

    private fun pairSimilarityFast(
        a: String,
        tokA: List<String>,
        b: String,
        tokB: List<String>,
        minScore: Double
    ): Double {
        if (a.isEmpty() || b.isEmpty()) return 0.0
        if (a == b) return 1.0
        val (tok, inter) = tokenJaccardSorted(tokA, tokB)
        val maxLen = max(a.length, b.length).toDouble()
        val minLen = min(a.length, b.length).toDouble()
        val lenRatio = minLen / maxLen

        // Poda rápida: evita alocar/calcular matriz de Levenshtein em pares impossíveis
        if (inter == 0 && lenRatio < 0.35) return 0.0
        val upperBound = (lenRatio * 0.65) + (tok * 0.35)
        if (upperBound < minScore) return 0.0

        val lev = normalizedLevenshtein(a, b)
        return (lev * 0.65) + (tok * 0.35)
    }

    private class PreparedTrack(track: PlaylistTrack) {
        val normTitle = normalizeBasic(track.title)
        val tokTitle = sortedTokens(normTitle)
        val normWithArtist = if (track.artist.isNotEmpty()) normalizeBasic("${track.artist} ${track.title}") else null
        val tokWithArtist = normWithArtist?.let { sortedTokens(it) }
        val normTitlePart = splitArtistTitle(track.title)?.second?.let { normalizeBasic(it) }
        val tokTitlePart = normTitlePart?.let { sortedTokens(it) }
    }

    private fun computeScore(pt: PreparedTrack, file: LocalAudioFile, cutoff: Double): Double {
        var best = pairSimilarityFast(pt.normTitle, pt.tokTitle, file.normFull, file.tokensFull, cutoff)
        best = max(best, pairSimilarityFast(pt.normTitle, pt.tokTitle, file.normNoTrackNum, file.tokensNoNum, max(cutoff, best)))
        if (pt.normWithArtist != null && pt.tokWithArtist != null) {
            best = max(best, pairSimilarityFast(pt.normWithArtist, pt.tokWithArtist, file.normFull, file.tokensFull, max(cutoff, best)))
            best = max(best, pairSimilarityFast(pt.normWithArtist, pt.tokWithArtist, file.normNoTrackNum, file.tokensNoNum, max(cutoff, best)))
        }
        if (file.normTitlePart != null && file.tokensTitle != null) {
            val req = max(cutoff, best) / 0.94
            best = max(best, pairSimilarityFast(pt.normTitle, pt.tokTitle, file.normTitlePart, file.tokensTitle, req) * 0.94)
        }
        if (pt.normTitlePart != null && pt.tokTitlePart != null) {
            val req1 = max(cutoff, best) / 0.94
            best = max(best, pairSimilarityFast(pt.normTitlePart, pt.tokTitlePart, file.normNoTrackNum, file.tokensNoNum, req1) * 0.94)
            if (file.normTitlePart != null && file.tokensTitle != null) {
                val req2 = max(cutoff, best) / 0.92
                best = max(best, pairSimilarityFast(pt.normTitlePart, pt.tokTitlePart, file.normTitlePart, file.tokensTitle, req2) * 0.92)
            }
        }
        return best
    }

    fun findExistingFlags(tracks: List<PlaylistTrack>, folder: File, cutoff: Double = 0.72): List<Boolean> {
        val files = try {
            scanAudioFolder(folder)
        } catch (_: Exception) {
            return List(tracks.size) { false }
        }
        if (files.isEmpty()) return List(tracks.size) { false }
        return tracks.map { t ->
            val pt = PreparedTrack(t)
            files.any { f -> computeScore(pt, f, cutoff) >= cutoff }
        }
    }

    fun analyzeMatches(
        tracks: List<PlaylistTrack>,
        files: List<LocalAudioFile>,
        cutoff: Double,
        spacing: SpacingMode,
        reverseOrder: Boolean
    ): AnalysisResult {
        // Pré-computa todas as faixas fora do loop N x M (fim do travamento!)
        val prepared = tracks.map { PreparedTrack(it) }

        data class Cand(val ti: Int, val fi: Int, val score: Double)
        val candidates = ArrayList<Cand>(min(tracks.size * 2, 1024))
        for (ti in prepared.indices) {
            val pt = prepared[ti]
            for (fi in files.indices) {
                val s = computeScore(pt, files[fi], cutoff)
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
