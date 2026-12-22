package com.nadizin.mp3tool

import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.AutoFixHigh
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.HealthAndSafety
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Sort
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

private val BgMain = Color(0xFF0C0E14)
private val BgCard = Color(0xFF141822)
private val BgElevated = Color(0xFF1C2130)
private val BorderSubtle = Color(0xFF293042)
private val AccentGreen = Color(0xFF22C55E)
private val AccentBlue = Color(0xFF38BDF8)
private val AccentIndigo = Color(0xFF6366F1)
private val AccentAmber = Color(0xFFF59E0B)
private val AccentRed = Color(0xFFF43F5E)
private val TextPrimary = Color(0xFFF1F5F9)
private val TextMuted = Color(0xFF94A3B8)

private enum class AppTab(val label: String) {
    DOWNLOAD("Baixar"),
    ORGANIZE("Organizar"),
    METADATA("Metadados"),
    HEALTH("Saúde")
}

data class DownloadUiItem(
    val track: PlaylistTrack,
    val selected: Boolean,
    val alreadyExists: Boolean,
    val status: TrackDlStatus = TrackDlStatus.Queued
)

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme(
                colorScheme = darkColorScheme(
                    background = BgMain,
                    surface = BgCard,
                    primary = AccentGreen,
                    onBackground = TextPrimary,
                    onSurface = TextPrimary
                )
            ) {
                MP3ToolAppScreen()
            }
        }
    }
}

private fun hasAllFilesPermission(): Boolean {
    return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
        Environment.isExternalStorageManager()
    } else {
        true
    }
}

private fun treeUriToFilePath(uri: Uri): String? {
    return try {
        val docId = DocumentsContract.getTreeDocumentId(uri)
        val parts = docId.split(":")
        val type = parts.getOrNull(0) ?: return null
        val rel = parts.getOrNull(1).orEmpty()
        if (type.equals("primary", ignoreCase = true)) {
            val base = Environment.getExternalStorageDirectory().absolutePath
            if (rel.isEmpty()) base else "$base/$rel"
        } else {
            "/storage/$type/$rel"
        }
    } catch (_: Exception) {
        null
    }
}

private fun defaultMusicDir(): String {
    return Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC)?.absolutePath
        ?: "/storage/emulated/0/Music"
}

@Composable
fun MP3ToolAppScreen() {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val lifecycleOwner = LocalLifecycleOwner.current

    var currentTab by remember { mutableStateOf(AppTab.DOWNLOAD) }
    var hasPermission by remember { mutableStateOf(hasAllFilesPermission()) }
    var sharedFolder by remember { mutableStateOf(defaultMusicDir()) }
    var isUpdatingEngine by remember { mutableStateOf(false) }
    var globalBanner by remember { mutableStateOf<Pair<Boolean, String>?>(null) }

    // Re-verifica permissão automaticamente ao voltar das Configurações do Android
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                hasPermission = hasAllFilesPermission()
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    val folderPicker = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocumentTree()
    ) { uri ->
        if (uri != null) {
            treeUriToFilePath(uri)?.let { sharedFolder = it }
        }
    }

    Scaffold(
        containerColor = BgMain,
        bottomBar = {
            NavigationBar(containerColor = BgCard) {
                AppTab.entries.forEach { tab ->
                    val icon = when (tab) {
                        AppTab.DOWNLOAD -> Icons.Default.Download
                        AppTab.ORGANIZE -> Icons.Default.Sort
                        AppTab.METADATA -> Icons.Default.AutoFixHigh
                        AppTab.HEALTH -> Icons.Default.HealthAndSafety
                    }
                    NavigationBarItem(
                        selected = currentTab == tab,
                        onClick = { currentTab = tab },
                        icon = { Icon(icon, contentDescription = tab.label) },
                        label = { Text(tab.label, fontSize = 12.sp) },
                        colors = NavigationBarItemDefaults.colors(
                            selectedIconColor = Color.Black,
                            selectedTextColor = AccentGreen,
                            indicatorColor = AccentGreen,
                            unselectedIconColor = TextMuted,
                            unselectedTextColor = TextMuted
                        )
                    )
                }
            }
        }
    ) { innerPadding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding)
                .padding(horizontal = 14.dp, vertical = 10.dp)
        ) {
            // Header superior
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween
            ) {
                Column {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            text = "MP3 Tool",
                            fontSize = 21.sp,
                            fontWeight = FontWeight.Bold,
                            color = TextPrimary
                        )
                        Spacer(modifier = Modifier.width(6.dp))
                        BadgeChip("v2.0", AccentIndigo)
                    }
                    Text(
                        text = "Baixar • Organizar • Metadados • Saúde",
                        fontSize = 11.sp,
                        color = TextMuted
                    )
                }

                IconButton(
                    enabled = !isUpdatingEngine,
                    onClick = {
                        isUpdatingEngine = true
                        globalBanner = false to "Atualizando motor yt-dlp..."
                        scope.launch {
                            val res = MP3ToolApp.updateYtDlp(context, force = true)
                            isUpdatingEngine = false
                            globalBanner = res.fold(
                                onSuccess = { false to "Motor atualizado: $it" },
                                onFailure = { true to "Erro ao atualizar: ${it.message}" }
                            )
                        }
                    }
                ) {
                    if (isUpdatingEngine) {
                        CircularProgressIndicator(
                            modifier = Modifier.size(20.dp),
                            strokeWidth = 2.dp,
                            color = AccentBlue
                        )
                    } else {
                        Icon(
                            Icons.Default.Refresh,
                            contentDescription = "Atualizar yt-dlp",
                            tint = AccentBlue
                        )
                    }
                }
            }

            if (!hasPermission && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                Spacer(modifier = Modifier.height(8.dp))
                PermissionBanner {
                    val intent = Intent(
                        Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                        Uri.parse("package:${context.packageName}")
                    )
                    context.startActivity(intent)
                }
            }

            globalBanner?.let { (isErr, msg) ->
                Spacer(modifier = Modifier.height(6.dp))
                StatusBanner(isErr, msg)
            }

            Spacer(modifier = Modifier.height(8.dp))

            when (currentTab) {
                AppTab.DOWNLOAD -> DownloadTabScreen(
                    folderPath = sharedFolder,
                    onFolderChange = { sharedFolder = it },
                    onPickFolder = { folderPicker.launch(null) },
                    onBanner = { globalBanner = it }
                )
                AppTab.ORGANIZE -> OrganizeTabScreen(
                    folderPath = sharedFolder,
                    onFolderChange = { sharedFolder = it },
                    onPickFolder = { folderPicker.launch(null) },
                    onBanner = { globalBanner = it }
                )
                AppTab.METADATA -> MetadataTabScreen(
                    folderPath = sharedFolder,
                    onFolderChange = { sharedFolder = it },
                    onPickFolder = { folderPicker.launch(null) },
                    onBanner = { globalBanner = it }
                )
                AppTab.HEALTH -> HealthTabScreen(
                    folderPath = sharedFolder,
                    onFolderChange = { sharedFolder = it },
                    onPickFolder = { folderPicker.launch(null) },
                    onBanner = { globalBanner = it }
                )
            }
        }
    }
}

@Composable
private fun DownloadTabScreen(
    folderPath: String,
    onFolderChange: (String) -> Unit,
    onPickFolder: () -> Unit,
    onBanner: (Pair<Boolean, String>?) -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()

    var urlInput by remember { mutableStateOf("") }
    var quality by remember { mutableStateOf("320K") }
    var cropSquare by remember { mutableStateOf(true) }
    var cleanTitle by remember { mutableStateOf(true) }
    var autoOrganize by remember { mutableStateOf(true) }
    var isLoading by remember { mutableStateOf(false) }
    var isDownloading by remember { mutableStateOf(false) }
    var playlistTitle by remember { mutableStateOf("") }
    var items by remember { mutableStateOf<List<DownloadUiItem>>(emptyList()) }

    Column(modifier = Modifier.fillMaxSize()) {
        // Card de controles
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .background(BgCard, RoundedCornerShape(12.dp))
                .border(1.dp, BorderSubtle, RoundedCornerShape(12.dp))
                .padding(12.dp)
        ) {
            OutlinedTextField(
                value = urlInput,
                onValueChange = { urlInput = it },
                label = { Text("Link da Playlist ou Música (YouTube)") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth()
            )
            Spacer(modifier = Modifier.height(6.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically
            ) {
                OutlinedTextField(
                    value = folderPath,
                    onValueChange = onFolderChange,
                    label = { Text("Pasta Destino") },
                    singleLine = true,
                    modifier = Modifier.weight(1f)
                )
                Spacer(modifier = Modifier.width(6.dp))
                Button(
                    onClick = onPickFolder,
                    colors = ButtonDefaults.buttonColors(containerColor = BgElevated)
                ) {
                    Text("Pasta", color = TextPrimary, fontSize = 12.sp)
                }
            }
            Spacer(modifier = Modifier.height(6.dp))

            // Chips de qualidade
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text("Áudio:", color = TextMuted, fontSize = 11.sp)
                listOf("320K" to "320k", "192K" to "192k", "128K" to "128k").forEach { (arg, lbl) ->
                    FilterChip(
                        selected = quality == arg,
                        onClick = { quality = arg },
                        label = { Text(lbl, fontSize = 11.sp) }
                    )
                }
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                FilterChip(
                    selected = cropSquare,
                    onClick = { cropSquare = !cropSquare },
                    label = { Text("Capa 1:1", fontSize = 11.sp) }
                )
                FilterChip(
                    selected = cleanTitle,
                    onClick = { cleanTitle = !cleanTitle },
                    label = { Text("Limpar Título", fontSize = 11.sp) }
                )
                FilterChip(
                    selected = autoOrganize,
                    onClick = { autoOrganize = !autoOrganize },
                    label = { Text("Auto-Data", fontSize = 11.sp) }
                )
            }

            Spacer(modifier = Modifier.height(6.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Button(
                    enabled = !isLoading && !isDownloading,
                    onClick = {
                        isLoading = true
                        onBanner(false to "Carregando faixas do YouTube...")
                        scope.launch {
                            try {
                                val (pl, existsFlags) = withContext(Dispatchers.IO) {
                                    val fetched = YouTubeFetcher.fetchSmart(urlInput, context)
                                    val flags = SongMatcher.findExistingFlags(fetched.tracks, File(folderPath))
                                    fetched to flags
                                }
                                playlistTitle = pl.playlistTitle
                                items = pl.tracks.mapIndexed { idx, t ->
                                    val exists = existsFlags.getOrElse(idx) { false }
                                    DownloadUiItem(t, selected = !exists, alreadyExists = exists)
                                }
                                val already = existsFlags.count { it }
                                onBanner(
                                    false to "${pl.tracks.size} faixa(s) via ${pl.engineUsed}" +
                                        if (already > 0) " ($already já na pasta)." else "."
                                )
                            } catch (e: Exception) {
                                onBanner(true to (e.message ?: "Erro ao carregar"))
                            } finally {
                                isLoading = false
                            }
                        }
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF2563EB)),
                    modifier = Modifier.weight(1f)
                ) {
                    Text(if (isLoading) "Buscando..." else "Carregar", fontWeight = FontWeight.Bold, color = Color.White)
                }

                if (isDownloading) {
                    Button(
                        onClick = {
                            YouTubeDownloader.requestCancel()
                            onBanner(false to "Cancelando download...")
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = AccentRed),
                        modifier = Modifier.weight(1f)
                    ) {
                        Text("Cancelar", fontWeight = FontWeight.Bold, color = Color.White)
                    }
                } else {
                    val selCount = items.count { it.selected }
                    Button(
                        enabled = selCount > 0 && !isLoading,
                        onClick = {
                            val selectedIndices = items.mapIndexedNotNull { idx, it -> if (it.selected) idx else null }
                            val selectedTracks = selectedIndices.map { items[it].track }
                            isDownloading = true
                            onBanner(false to "Baixando ${selectedTracks.size} música(s)...")
                            scope.launch {
                                val (done, skipped, failed) = YouTubeDownloader.downloadQueue(
                                    context = context,
                                    tracks = selectedTracks,
                                    config = DownloadConfig(
                                        destFolder = File(folderPath),
                                        qualityKbps = quality,
                                        cropCoverSquare = cropSquare,
                                        cleanTitle = cleanTitle,
                                        autoOrganizeDates = autoOrganize
                                    )
                                ) { qPos, status ->
                                    val realIdx = selectedIndices[qPos]
                                    items = items.toMutableList().also { list ->
                                        list[realIdx] = list[realIdx].copy(status = status)
                                    }
                                }
                                isDownloading = false
                                onBanner(
                                    (failed > 0) to "Concluído: $done baixadas | $skipped puladas | $failed falhas."
                                )
                            }
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = AccentGreen),
                        modifier = Modifier.weight(1f)
                    ) {
                        Text("Baixar ($selCount)", fontWeight = FontWeight.Bold, color = Color.Black)
                    }
                }
            }
        }

        if (items.isNotEmpty()) {
            Spacer(modifier = Modifier.height(6.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = playlistTitle,
                    color = TextPrimary,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )
                TextButton(onClick = { items = items.map { it.copy(selected = true) } }) {
                    Text("Todas", fontSize = 11.sp)
                }
                TextButton(onClick = { items = items.map { it.copy(selected = !it.alreadyExists) } }) {
                    Text("Faltantes", fontSize = 11.sp)
                }
                TextButton(onClick = { items = items.map { it.copy(selected = false) } }) {
                    Text("Nenhuma", fontSize = 11.sp)
                }
            }

            LazyColumn(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .background(BgCard, RoundedCornerShape(12.dp))
                    .border(1.dp, BorderSubtle, RoundedCornerShape(12.dp))
                    .padding(6.dp),
                verticalArrangement = Arrangement.spacedBy(5.dp)
            ) {
                itemsIndexed(items, key = { _, it -> "${it.track.index}_${it.track.videoId}" }) { idx, item ->
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(BgElevated, RoundedCornerShape(8.dp))
                            .clickable(enabled = !isDownloading) {
                                items = items.toMutableList().also {
                                    it[idx] = it[idx].copy(selected = !it[idx].selected)
                                }
                            }
                            .padding(horizontal = 6.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Checkbox(
                            checked = item.selected,
                            enabled = !isDownloading,
                            onCheckedChange = { checked ->
                                items = items.toMutableList().also {
                                    it[idx] = it[idx].copy(selected = checked)
                                }
                            }
                        )
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = "${item.track.index}. ${item.track.title}",
                                color = TextPrimary,
                                fontSize = 12.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                if (item.track.artist.isNotBlank()) {
                                    Text(
                                        text = item.track.artist,
                                        color = TextMuted,
                                        fontSize = 10.sp,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                }
                                if (item.alreadyExists) {
                                    Text("na pasta", color = AccentAmber, fontSize = 10.sp)
                                }
                            }
                        }
                        Spacer(modifier = Modifier.width(6.dp))
                        when (val st = item.status) {
                            TrackDlStatus.Queued -> item.track.durationText?.let {
                                Text(it, color = TextMuted, fontSize = 10.sp)
                            }
                            is TrackDlStatus.Downloading -> Text(
                                "${(st.progress * 100).toInt()}%",
                                color = AccentBlue,
                                fontSize = 11.sp,
                                fontWeight = FontWeight.Bold
                            )
                            TrackDlStatus.Done -> BadgeChip("OK", AccentGreen)
                            is TrackDlStatus.Skipped -> BadgeChip(st.reason, AccentAmber)
                            is TrackDlStatus.Failed -> BadgeChip("Erro", AccentRed)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun OrganizeTabScreen(
    folderPath: String,
    onFolderChange: (String) -> Unit,
    onPickFolder: () -> Unit,
    onBanner: (Pair<Boolean, String>?) -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()

    var playlistUrl by remember { mutableStateOf("") }
    var cutoff by remember { mutableFloatStateOf(0.60f) }
    var spacing by remember { mutableStateOf(SpacingMode.DAYS) }
    var reverseOrder by remember { mutableStateOf(false) }

    var isLoading by remember { mutableStateOf(false) }
    var isApplying by remember { mutableStateOf(false) }
    var playlistCache by remember { mutableStateOf<PlaylistResult?>(null) }
    var filesCache by remember { mutableStateOf<List<LocalAudioFile>?>(null) }
    var analysis by remember { mutableStateOf<AnalysisResult?>(null) }
    var recomputeJob by remember { mutableStateOf<Job?>(null) }

    // Recálculo 100% fora da Main Thread com debounce (elimina totalmente o ANR!)
    fun scheduleRecompute(immediate: Boolean = false) {
        val pl = playlistCache ?: return
        val fl = filesCache ?: return
        recomputeJob?.cancel()
        recomputeJob = scope.launch {
            if (!immediate) delay(180)
            val res = withContext(Dispatchers.Default) {
                SongMatcher.analyzeMatches(pl.tracks, fl, cutoff.toDouble(), spacing, reverseOrder)
            }
            analysis = res
        }
    }

    Column(modifier = Modifier.fillMaxSize()) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .background(BgCard, RoundedCornerShape(12.dp))
                .border(1.dp, BorderSubtle, RoundedCornerShape(12.dp))
                .padding(12.dp)
        ) {
            OutlinedTextField(
                value = playlistUrl,
                onValueChange = { playlistUrl = it },
                label = { Text("Link da Playlist (YouTube / YT Music)") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth()
            )
            Spacer(modifier = Modifier.height(6.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically
            ) {
                OutlinedTextField(
                    value = folderPath,
                    onValueChange = onFolderChange,
                    label = { Text("Pasta das Músicas") },
                    singleLine = true,
                    modifier = Modifier.weight(1f)
                )
                Spacer(modifier = Modifier.width(6.dp))
                Button(
                    onClick = onPickFolder,
                    colors = ButtonDefaults.buttonColors(containerColor = BgElevated)
                ) {
                    Text("Pasta", color = TextPrimary, fontSize = 12.sp)
                }
            }
            Spacer(modifier = Modifier.height(6.dp))
            Text(
                text = "Sensibilidade: ${"%.2f".format(cutoff)}",
                color = TextMuted,
                fontSize = 11.sp
            )
            Slider(
                value = cutoff,
                onValueChange = {
                    cutoff = it
                    scheduleRecompute(false)
                },
                valueRange = 0.40f..0.90f,
                steps = 9
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(
                        checked = reverseOrder,
                        onCheckedChange = {
                            reverseOrder = it
                            scheduleRecompute(true)
                        }
                    )
                    Text("Inverter", color = TextMuted, fontSize = 11.sp)
                }
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    SpacingMode.entries.forEach { mode ->
                        FilterChip(
                            selected = spacing == mode,
                            onClick = {
                                spacing = mode
                                scheduleRecompute(true)
                            },
                            label = {
                                Text(
                                    when (mode) {
                                        SpacingMode.DAYS -> "Dias"
                                        SpacingMode.HOURS -> "Horas"
                                        SpacingMode.SECONDS -> "5s"
                                    },
                                    fontSize = 11.sp
                                )
                            }
                        )
                    }
                }
            }
            Spacer(modifier = Modifier.height(6.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Button(
                    enabled = !isLoading && !isApplying,
                    onClick = {
                        isLoading = true
                        onBanner(false to "Buscando playlist e escaneando pasta...")
                        scope.launch {
                            try {
                                val (pl, fl, res) = withContext(Dispatchers.IO) {
                                    val p = YouTubeFetcher.fetchSmart(playlistUrl, context)
                                    val f = SongMatcher.scanAudioFolder(File(folderPath))
                                    val r = withContext(Dispatchers.Default) {
                                        SongMatcher.analyzeMatches(p.tracks, f, cutoff.toDouble(), spacing, reverseOrder)
                                    }
                                    Triple(p, f, r)
                                }
                                playlistCache = pl
                                filesCache = fl
                                analysis = res
                                onBanner(
                                    false to "Análise pronta (${pl.engineUsed}): ${res.summary.matchedCount}/${pl.tracks.size} match."
                                )
                            } catch (e: Exception) {
                                onBanner(true to (e.message ?: "Erro ao analisar"))
                            } finally {
                                isLoading = false
                            }
                        }
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF2563EB)),
                    modifier = Modifier.weight(1f)
                ) {
                    Text(if (isLoading) "Analisando..." else "1. Analisar", fontWeight = FontWeight.Bold, color = Color.White)
                }

                Button(
                    enabled = !isLoading && !isApplying && (analysis?.summary?.matchedCount ?: 0) > 0,
                    onClick = {
                        val current = analysis ?: return@Button
                        isApplying = true
                        onBanner(false to "Aplicando datas nos arquivos...")
                        scope.launch {
                            val (updatedRows, adj, err) = withContext(Dispatchers.IO) {
                                SongMatcher.applyTimestamps(current.rows)
                            }
                            analysis = current.copy(rows = updatedRows)
                            isApplying = false
                            onBanner(
                                if (err == 0) false to "Sincronizado! $adj músicas ajustadas."
                                else true to "Ajustadas: $adj | Erros: $err (verifique permissão)."
                            )
                        }
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = AccentGreen),
                    modifier = Modifier.weight(1f)
                ) {
                    Text(if (isApplying) "Aplicando..." else "2. Sincronizar", fontWeight = FontWeight.Bold, color = Color.Black)
                }
            }
        }

        analysis?.let { res ->
            Spacer(modifier = Modifier.height(8.dp))
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                KpiBox("YouTube", res.summary.totalYt.toString(), TextPrimary, Modifier.weight(1f))
                KpiBox("Pasta", res.summary.totalFiles.toString(), AccentBlue, Modifier.weight(1f))
                KpiBox("Match", res.summary.matchedCount.toString(), AccentGreen, Modifier.weight(1f))
                KpiBox("Faltam", res.summary.unmatchedCount.toString(), AccentAmber, Modifier.weight(1f))
            }
            Spacer(modifier = Modifier.height(6.dp))
            val sdf = remember { SimpleDateFormat("dd/MM/yy HH:mm", Locale.getDefault()) }
            LazyColumn(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .background(BgCard, RoundedCornerShape(12.dp))
                    .border(1.dp, BorderSubtle, RoundedCornerShape(12.dp))
                    .padding(6.dp),
                verticalArrangement = Arrangement.spacedBy(5.dp)
            ) {
                items(res.rows, key = { it.playlistIndex }) { row ->
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(BgElevated, RoundedCornerShape(8.dp))
                            .padding(horizontal = 10.dp, vertical = 7.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text("${row.playlistIndex}.", color = TextMuted, fontSize = 11.sp, modifier = Modifier.width(28.dp))
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                row.ytTitle,
                                color = TextPrimary,
                                fontSize = 12.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            Text(
                                row.matchedFile?.fileName ?: "não encontrado",
                                color = if (row.matchedFile != null) AccentBlue else AccentRed,
                                fontSize = 10.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                        Column(horizontalAlignment = Alignment.End) {
                            if (row.matchedFile != null) {
                                Text("${(row.score * 100).toInt()}%", color = AccentGreen, fontSize = 11.sp, fontWeight = FontWeight.Bold)
                                row.plannedTimeMillis?.let {
                                    Text(sdf.format(Date(it)), color = TextMuted, fontSize = 9.sp)
                                }
                            }
                            if (row.appliedOk == true) Text("Aplicado", color = AccentGreen, fontSize = 9.sp)
                            else if (row.appliedOk == false) Text("Erro", color = AccentRed, fontSize = 9.sp)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun MetadataTabScreen(
    folderPath: String,
    onFolderChange: (String) -> Unit,
    onPickFolder: () -> Unit,
    onBanner: (Pair<Boolean, String>?) -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()

    var filterMode by remember { mutableStateOf(EnrichFilterMode.MISSING_ONLY) }
    var embedCover by remember { mutableStateOf(true) }
    var overwrite by remember { mutableStateOf(false) }
    var isScanning by remember { mutableStateOf(false) }
    var isApplying by remember { mutableStateOf(false) }
    var progress by remember { mutableStateOf(Triple(0, 0, "")) }
    var items by remember { mutableStateOf<List<EnrichUiItem>>(emptyList()) }

    Column(modifier = Modifier.fillMaxSize()) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .background(BgCard, RoundedCornerShape(12.dp))
                .border(1.dp, BorderSubtle, RoundedCornerShape(12.dp))
                .padding(12.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically
            ) {
                OutlinedTextField(
                    value = folderPath,
                    onValueChange = onFolderChange,
                    label = { Text("Pasta dos MP3s") },
                    singleLine = true,
                    modifier = Modifier.weight(1f)
                )
                Spacer(modifier = Modifier.width(6.dp))
                Button(
                    onClick = onPickFolder,
                    colors = ButtonDefaults.buttonColors(containerColor = BgElevated)
                ) {
                    Text("Pasta", color = TextPrimary, fontSize = 12.sp)
                }
            }
            Spacer(modifier = Modifier.height(6.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                FilterChip(
                    selected = filterMode == EnrichFilterMode.MISSING_ONLY,
                    onClick = {
                        filterMode = if (filterMode == EnrichFilterMode.MISSING_ONLY) {
                            EnrichFilterMode.ALL_MP3
                        } else {
                            EnrichFilterMode.MISSING_ONLY
                        }
                    },
                    label = {
                        Text(
                            if (filterMode == EnrichFilterMode.MISSING_ONLY) "Só sem tags" else "Todos",
                            fontSize = 11.sp
                        )
                    }
                )
                FilterChip(
                    selected = embedCover,
                    onClick = { embedCover = !embedCover },
                    label = { Text("Capa 1:1", fontSize = 11.sp) }
                )
                FilterChip(
                    selected = overwrite,
                    onClick = { overwrite = !overwrite },
                    label = { Text("Sobrescrever", fontSize = 11.sp) }
                )
            }
            Spacer(modifier = Modifier.height(6.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                val busy = isScanning || isApplying
                if (busy) {
                    Button(
                        onClick = {
                            MetadataEnricher.cancelRequested = true
                            onBanner(false to "Cancelando...")
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = AccentRed),
                        modifier = Modifier.weight(1f)
                    ) {
                        Text("Cancelar", fontWeight = FontWeight.Bold, color = Color.White)
                    }
                } else {
                    Button(
                        onClick = {
                            isScanning = true
                            progress = Triple(0, 0, "")
                            onBanner(false to "Buscando metadados online (iTunes / Deezer)...")
                            scope.launch {
                                try {
                                    val found = MetadataEnricher.scanAndFetch(
                                        folder = File(folderPath),
                                        mode = filterMode
                                    ) { d, t, name -> progress = Triple(d, t, name) }
                                    items = found
                                    val online = found.count { it.found != null && it.found.source != "Arquivo" }
                                    onBanner(
                                        false to if (found.isEmpty()) {
                                            "Nenhum MP3 precisando de metadados."
                                        } else {
                                            "${found.size} analisado(s) | $online encontrado(s) online."
                                        }
                                    )
                                } catch (e: Exception) {
                                    onBanner(true to (e.message ?: "Erro ao buscar metadados"))
                                } finally {
                                    isScanning = false
                                }
                            }
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF2563EB)),
                        modifier = Modifier.weight(1f)
                    ) {
                        Text("1. Buscar", fontWeight = FontWeight.Bold, color = Color.White)
                    }
                }

                val selCount = items.count { it.selected && it.found != null }
                Button(
                    enabled = !busy && selCount > 0,
                    onClick = {
                        isApplying = true
                        progress = Triple(0, selCount, "Gravando ID3v2.3...")
                        onBanner(false to "Gravando metadados em $selCount música(s)...")
                        scope.launch {
                            val (updatedList, okCount, errCount) = MetadataEnricher.applySelected(
                                context = context,
                                items = items,
                                embedCover = embedCover,
                                overwrite = overwrite
                            ) { d, t -> progress = Triple(d, t, "Gravando...") }
                            items = updatedList
                            isApplying = false
                            onBanner(
                                (errCount > 0) to "ID3v2.3 salvo! $okCount atualizadas | $errCount erros."
                            )
                        }
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = AccentGreen),
                    modifier = Modifier.weight(1f)
                ) {
                    Text("2. Aplicar ($selCount)", fontWeight = FontWeight.Bold, color = Color.Black)
                }
            }

            if ((isScanning || isApplying) && progress.second > 0) {
                Spacer(modifier = Modifier.height(6.dp))
                LinearProgressIndicator(
                    progress = { progress.first.toFloat() / progress.second.toFloat() },
                    modifier = Modifier.fillMaxWidth()
                )
                Text(
                    "${progress.first}/${progress.second} • ${progress.third}",
                    color = TextMuted,
                    fontSize = 10.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }

        if (items.isNotEmpty()) {
            Spacer(modifier = Modifier.height(6.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text("${items.size} faixa(s)", color = TextMuted, fontSize = 11.sp, modifier = Modifier.weight(1f))
                TextButton(onClick = { items = items.map { it.copy(selected = it.found != null) } }) {
                    Text("Todas", fontSize = 11.sp)
                }
                TextButton(onClick = { items = items.map { it.copy(selected = false) } }) {
                    Text("Nenhuma", fontSize = 11.sp)
                }
            }

            LazyColumn(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .background(BgCard, RoundedCornerShape(12.dp))
                    .border(1.dp, BorderSubtle, RoundedCornerShape(12.dp))
                    .padding(6.dp),
                verticalArrangement = Arrangement.spacedBy(5.dp)
            ) {
                itemsIndexed(items, key = { _, it -> it.file.absolutePath }) { idx, item ->
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(BgElevated, RoundedCornerShape(8.dp))
                            .clickable(enabled = !isScanning && !isApplying && item.found != null) {
                                items = items.toMutableList().also {
                                    it[idx] = it[idx].copy(selected = !it[idx].selected)
                                }
                            }
                            .padding(horizontal = 6.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Checkbox(
                            checked = item.selected,
                            enabled = !isScanning && !isApplying && item.found != null,
                            onCheckedChange = { checked ->
                                items = items.toMutableList().also {
                                    it[idx] = it[idx].copy(selected = checked)
                                }
                            }
                        )
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                item.fileName,
                                color = TextPrimary,
                                fontSize = 12.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            val found = item.found
                            if (found != null) {
                                val yr = found.year?.let { " ($it)" }.orEmpty()
                                val desc = buildString {
                                    if (found.artist.isNotBlank()) append("${found.artist} — ")
                                    append(found.title)
                                    if (found.album.isNotBlank()) append(" • ${found.album}")
                                    append(yr)
                                }
                                Text(
                                    desc,
                                    color = AccentBlue,
                                    fontSize = 10.sp,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                            } else {
                                Text(item.current.missingSummary(), color = AccentAmber, fontSize = 10.sp)
                            }
                        }
                        Spacer(modifier = Modifier.width(6.dp))
                        when {
                            item.appliedOk == true -> BadgeChip("Salvo", AccentGreen)
                            item.appliedOk == false -> BadgeChip("Erro", AccentRed)
                            item.found != null -> {
                                val c = when {
                                    item.found.confidence >= 0.80 && item.found.source != "Arquivo" -> AccentGreen
                                    item.found.confidence >= 0.65 && item.found.source != "Arquivo" -> AccentBlue
                                    else -> AccentAmber
                                }
                                BadgeChip("${item.found.source} ${(item.found.confidence * 100).toInt()}%", c)
                            }
                            else -> BadgeChip("N/D", TextMuted)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun HealthTabScreen(
    folderPath: String,
    onFolderChange: (String) -> Unit,
    onPickFolder: () -> Unit,
    onBanner: (Pair<Boolean, String>?) -> Unit
) {
    val scope = rememberCoroutineScope()
    var isScanning by remember { mutableStateOf(false) }
    var progress by remember { mutableStateOf(0 to 0) }
    var report by remember { mutableStateOf<AndroidHealthReport?>(null) }

    Column(modifier = Modifier.fillMaxSize()) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .background(BgCard, RoundedCornerShape(12.dp))
                .border(1.dp, BorderSubtle, RoundedCornerShape(12.dp))
                .padding(12.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically
            ) {
                OutlinedTextField(
                    value = folderPath,
                    onValueChange = onFolderChange,
                    label = { Text("Pasta para Verificar") },
                    singleLine = true,
                    modifier = Modifier.weight(1f)
                )
                Spacer(modifier = Modifier.width(6.dp))
                Button(
                    onClick = onPickFolder,
                    colors = ButtonDefaults.buttonColors(containerColor = BgElevated)
                ) {
                    Text("Pasta", color = TextPrimary, fontSize = 12.sp)
                }
            }
            Spacer(modifier = Modifier.height(8.dp))
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(
                    enabled = !isScanning,
                    onClick = {
                        isScanning = true
                        progress = 0 to 0
                        onBanner(false to "Verificando integridade dos arquivos...")
                        scope.launch {
                            try {
                                val res = AudioHealthChecker.scanFolder(File(folderPath)) { d, t ->
                                    progress = d to t
                                }
                                report = res
                                onBanner(
                                    (res.corruptedCount > 0) to
                                        "Pronto: ${res.total} arquivos | ${res.corruptedCount} corrompidos | ${res.warningCount} avisos."
                                )
                            } catch (e: Exception) {
                                onBanner(true to (e.message ?: "Erro ao verificar pasta"))
                            } finally {
                                isScanning = false
                            }
                        }
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF2563EB)),
                    modifier = Modifier.weight(1f)
                ) {
                    Text(if (isScanning) "Escaneando..." else "Verificar Saúde", fontWeight = FontWeight.Bold, color = Color.White)
                }

                val corrCount = report?.corruptedCount ?: 0
                if (corrCount > 0) {
                    Button(
                        onClick = {
                            val r = report ?: return@Button
                            scope.launch {
                                val (moved, err) = AudioHealthChecker.quarantineCorrupted(r.entries, r.folder)
                                val remaining = r.entries.filter { it.status != AndroidHealthStatus.CORRUPTED }
                                report = r.copy(
                                    entries = remaining,
                                    total = remaining.size,
                                    corruptedCount = 0
                                )
                                onBanner((err > 0) to "$moved movidos para _Corrompidos ($err erros).")
                            }
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = AccentAmber)
                    ) {
                        Text("Quarentena ($corrCount)", color = Color.Black, fontWeight = FontWeight.Bold, fontSize = 12.sp)
                    }
                }
            }

            if (isScanning && progress.second > 0) {
                Spacer(modifier = Modifier.height(6.dp))
                LinearProgressIndicator(
                    progress = { progress.first.toFloat() / progress.second.toFloat() },
                    modifier = Modifier.fillMaxWidth()
                )
                Text("${progress.first}/${progress.second}", color = TextMuted, fontSize = 10.sp)
            }
        }

        report?.let { r ->
            Spacer(modifier = Modifier.height(8.dp))
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                KpiBox("Total", r.total.toString(), TextPrimary, Modifier.weight(1f))
                KpiBox("OK", r.okCount.toString(), AccentGreen, Modifier.weight(1f))
                KpiBox("Avisos", r.warningCount.toString(), AccentAmber, Modifier.weight(1f))
                KpiBox("Corromp.", r.corruptedCount.toString(), AccentRed, Modifier.weight(1f))
            }
            Spacer(modifier = Modifier.height(6.dp))
            LazyColumn(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .background(BgCard, RoundedCornerShape(12.dp))
                    .border(1.dp, BorderSubtle, RoundedCornerShape(12.dp))
                    .padding(6.dp),
                verticalArrangement = Arrangement.spacedBy(5.dp)
            ) {
                items(r.entries, key = { it.file.absolutePath }) { e ->
                    val badgeColor = when (e.status) {
                        AndroidHealthStatus.OK -> AccentGreen
                        AndroidHealthStatus.WARNING -> AccentAmber
                        AndroidHealthStatus.CORRUPTED -> AccentRed
                    }
                    val badgeLabel = when (e.status) {
                        AndroidHealthStatus.OK -> "OK"
                        AndroidHealthStatus.WARNING -> "Aviso"
                        AndroidHealthStatus.CORRUPTED -> "Corromp."
                    }
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(BgElevated, RoundedCornerShape(8.dp))
                            .padding(horizontal = 10.dp, vertical = 7.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                e.fileName,
                                color = TextPrimary,
                                fontSize = 12.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            Text(
                                text = if (e.issues.isEmpty()) "Arquivo íntegro" else e.issues.joinToString(" • "),
                                color = TextMuted,
                                fontSize = 10.sp,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                        Spacer(modifier = Modifier.width(6.dp))
                        BadgeChip(badgeLabel, badgeColor)
                    }
                }
            }
        }
    }
}

@Composable
private fun PermissionBanner(onAllow: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(AccentAmber.copy(alpha = 0.14f), RoundedCornerShape(10.dp))
            .border(1.dp, AccentAmber.copy(alpha = 0.5f), RoundedCornerShape(10.dp))
            .padding(10.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(
            text = "Permita acesso aos arquivos para baixar e organizar MP3s.",
            color = AccentAmber,
            fontSize = 11.sp,
            modifier = Modifier.weight(1f)
        )
        Spacer(modifier = Modifier.width(8.dp))
        Button(
            onClick = onAllow,
            colors = ButtonDefaults.buttonColors(containerColor = AccentAmber)
        ) {
            Text("Permitir", color = Color.Black, fontWeight = FontWeight.Bold, fontSize = 11.sp)
        }
    }
}

@Composable
private fun StatusBanner(isErr: Boolean, msg: String) {
    val c = if (isErr) AccentRed else AccentGreen
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .background(c.copy(alpha = 0.14f), RoundedCornerShape(8.dp))
            .border(1.dp, c.copy(alpha = 0.45f), RoundedCornerShape(8.dp))
            .padding(horizontal = 10.dp, vertical = 7.dp)
    ) {
        Text(text = msg, color = c, fontSize = 12.sp)
    }
}

@Composable
private fun BadgeChip(text: String, color: Color) {
    Box(
        modifier = Modifier
            .background(color.copy(alpha = 0.16f), RoundedCornerShape(10.dp))
            .border(1.dp, color.copy(alpha = 0.45f), RoundedCornerShape(10.dp))
            .padding(horizontal = 7.dp, vertical = 2.dp)
    ) {
        Text(text = text, color = color, fontSize = 10.sp, fontWeight = FontWeight.Bold)
    }
}

@Composable
private fun KpiBox(label: String, value: String, color: Color, modifier: Modifier = Modifier) {
    Column(
        modifier = modifier
            .background(BgCard, RoundedCornerShape(8.dp))
            .border(1.dp, BorderSubtle, RoundedCornerShape(8.dp))
            .padding(7.dp),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Text(text = label, color = TextMuted, fontSize = 10.sp)
        Text(text = value, color = color, fontSize = 15.sp, fontWeight = FontWeight.Bold)
    }
}
