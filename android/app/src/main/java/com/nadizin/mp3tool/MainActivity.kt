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
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Album
import androidx.compose.material.icons.rounded.DarkMode
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.FactCheck
import androidx.compose.material.icons.rounded.FolderOpen
import androidx.compose.material.icons.rounded.LightMode
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.SwapVert
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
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

private val DarkColorScheme = darkColorScheme(
    primary = Color(0xFF22C55E),
    onPrimary = Color(0xFF052110),
    primaryContainer = Color(0xFF143521),
    onPrimaryContainer = Color(0xFFA7F3C0),
    secondary = Color(0xFF94A3B8),
    onSecondary = Color(0xFF0F172A),
    secondaryContainer = Color(0xFF1F2430),
    onSecondaryContainer = Color(0xFFE2E8F0),
    background = Color(0xFF0E1015),
    onBackground = Color(0xFFEEF1F6),
    surface = Color(0xFF0E1015),
    onSurface = Color(0xFFEEF1F6),
    surfaceVariant = Color(0xFF171B24),
    onSurfaceVariant = Color(0xFF9AA5B8),
    surfaceContainerLow = Color(0xFF13161D),
    surfaceContainer = Color(0xFF171B24),
    surfaceContainerHigh = Color(0xFF1F2430),
    outline = Color(0xFF3A4356),
    outlineVariant = Color(0xFF262C3B),
    error = Color(0xFFF43F5E),
    onError = Color(0xFFFFFFFF),
    errorContainer = Color(0xFF3F131E),
    onErrorContainer = Color(0xFFFFB4C2),
    tertiary = Color(0xFFF59E0B),
    onTertiary = Color(0xFF261800)
)

private val LightColorScheme = lightColorScheme(
    primary = Color(0xFF15803D),
    onPrimary = Color(0xFFFFFFFF),
    primaryContainer = Color(0xFFDCF5E5),
    onPrimaryContainer = Color(0xFF06401C),
    secondary = Color(0xFF475569),
    onSecondary = Color(0xFFFFFFFF),
    secondaryContainer = Color(0xFFE8EDF3),
    onSecondaryContainer = Color(0xFF1E293B),
    background = Color(0xFFF6F7F9),
    onBackground = Color(0xFF12161F),
    surface = Color(0xFFF6F7F9),
    onSurface = Color(0xFF12161F),
    surfaceVariant = Color(0xFFECEFF3),
    onSurfaceVariant = Color(0xFF566070),
    surfaceContainerLow = Color(0xFFECEFF3),
    surfaceContainer = Color(0xFFFFFFFF),
    surfaceContainerHigh = Color(0xFFE5EAF0),
    outline = Color(0xFF9BA6B6),
    outlineVariant = Color(0xFFD8DEE8),
    error = Color(0xFFBE123C),
    onError = Color(0xFFFFFFFF),
    errorContainer = Color(0xFFFFE4EA),
    onErrorContainer = Color(0xFF700822),
    tertiary = Color(0xFFB45309),
    onTertiary = Color(0xFFFFFFFF)
)

private enum class AppTab(val navLabel: String, val topTitle: String) {
    DOWNLOAD("Baixar", "Baixar do YouTube"),
    ORGANIZE("Organizar", "Organizar Datas"),
    METADATA("Metadados", "Preencher Metadados"),
    HEALTH("Saúde", "Verificar Saúde")
}

data class DownloadUiItem(
    val track: PlaylistTrack,
    val selected: Boolean,
    val alreadyExists: Boolean,
    val status: TrackDlStatus = TrackDlStatus.Queued
)

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        setContent {
            val systemDark = isSystemInDarkTheme()
            var darkTheme by remember { mutableStateOf(systemDark) }
            MaterialTheme(
                colorScheme = if (darkTheme) DarkColorScheme else LightColorScheme
            ) {
                MP3ToolAppScreen(
                    darkTheme = darkTheme,
                    onToggleTheme = { darkTheme = !darkTheme }
                )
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

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MP3ToolAppScreen(
    darkTheme: Boolean,
    onToggleTheme: () -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val lifecycleOwner = LocalLifecycleOwner.current
    val snackbarHostState = remember { SnackbarHostState() }

    var currentTab by remember { mutableStateOf(AppTab.DOWNLOAD) }
    var hasPermission by remember { mutableStateOf(hasAllFilesPermission()) }
    var sharedFolder by remember { mutableStateOf(defaultMusicDir()) }
    var isUpdatingEngine by remember { mutableStateOf(false) }

    fun notify(isErr: Boolean, message: String) {
        scope.launch {
            snackbarHostState.currentSnackbarData?.dismiss()
            snackbarHostState.showSnackbar(
                message = if (isErr) "Erro: $message" else message,
                duration = SnackbarDuration.Short
            )
        }
    }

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
        modifier = Modifier.fillMaxSize(),
        containerColor = MaterialTheme.colorScheme.background,
        snackbarHost = { SnackbarHost(hostState = snackbarHostState) },
        topBar = {
            TopAppBar(
                title = {
                    Text(
                        text = currentTab.topTitle,
                        style = MaterialTheme.typography.titleLarge,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                },
                colors = TopAppBarDefaults.topAppBarColors(
                    containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
                    titleContentColor = MaterialTheme.colorScheme.onSurface
                ),
                actions = {
                    IconButton(onClick = onToggleTheme) {
                        Icon(
                            imageVector = if (darkTheme) Icons.Rounded.LightMode else Icons.Rounded.DarkMode,
                            contentDescription = if (darkTheme) "Ativar tema claro" else "Ativar tema escuro"
                        )
                    }
                    IconButton(
                        enabled = !isUpdatingEngine,
                        onClick = {
                            isUpdatingEngine = true
                            notify(false, "Atualizando motor yt-dlp...")
                            scope.launch {
                                val res = MP3ToolApp.updateYtDlp(context, force = true)
                                isUpdatingEngine = false
                                res.fold(
                                    onSuccess = { notify(false, "Motor atualizado: $it") },
                                    onFailure = { notify(true, it.message ?: "falha ao atualizar") }
                                )
                            }
                        }
                    ) {
                        if (isUpdatingEngine) {
                            CircularProgressIndicator(
                                modifier = Modifier.size(20.dp),
                                strokeWidth = 2.dp,
                                color = MaterialTheme.colorScheme.primary
                            )
                        } else {
                            Icon(
                                imageVector = Icons.Rounded.Refresh,
                                contentDescription = "Atualizar yt-dlp"
                            )
                        }
                    }
                }
            )
        },
        bottomBar = {
            NavigationBar(containerColor = MaterialTheme.colorScheme.surfaceContainerLow) {
                AppTab.entries.forEach { tab ->
                    val icon = when (tab) {
                        AppTab.DOWNLOAD -> Icons.Rounded.Download
                        AppTab.ORGANIZE -> Icons.Rounded.SwapVert
                        AppTab.METADATA -> Icons.Rounded.Album
                        AppTab.HEALTH -> Icons.Rounded.FactCheck
                    }
                    NavigationBarItem(
                        selected = currentTab == tab,
                        onClick = { currentTab = tab },
                        icon = { Icon(icon, contentDescription = tab.navLabel) },
                        label = { Text(tab.navLabel, style = MaterialTheme.typography.labelMedium) },
                        colors = NavigationBarItemDefaults.colors(
                            selectedIconColor = MaterialTheme.colorScheme.onPrimary,
                            selectedTextColor = MaterialTheme.colorScheme.primary,
                            indicatorColor = MaterialTheme.colorScheme.primary,
                            unselectedIconColor = MaterialTheme.colorScheme.onSurfaceVariant,
                            unselectedTextColor = MaterialTheme.colorScheme.onSurfaceVariant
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
                .imePadding()
                .padding(horizontal = 16.dp, vertical = 12.dp)
        ) {
            if (!hasPermission && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                PermissionCard {
                    val intent = Intent(
                        Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                        Uri.parse("package:${context.packageName}")
                    )
                    context.startActivity(intent)
                }
                Spacer(modifier = Modifier.height(12.dp))
            }

            when (currentTab) {
                AppTab.DOWNLOAD -> DownloadTabScreen(
                    folderPath = sharedFolder,
                    onFolderChange = { sharedFolder = it },
                    onPickFolder = { folderPicker.launch(null) },
                    onNotify = { isErr, msg -> notify(isErr, msg) }
                )
                AppTab.ORGANIZE -> OrganizeTabScreen(
                    folderPath = sharedFolder,
                    onFolderChange = { sharedFolder = it },
                    onPickFolder = { folderPicker.launch(null) },
                    onNotify = { isErr, msg -> notify(isErr, msg) }
                )
                AppTab.METADATA -> MetadataTabScreen(
                    folderPath = sharedFolder,
                    onFolderChange = { sharedFolder = it },
                    onPickFolder = { folderPicker.launch(null) },
                    onNotify = { isErr, msg -> notify(isErr, msg) }
                )
                AppTab.HEALTH -> HealthTabScreen(
                    folderPath = sharedFolder,
                    onFolderChange = { sharedFolder = it },
                    onPickFolder = { folderPicker.launch(null) },
                    onNotify = { isErr, msg -> notify(isErr, msg) }
                )
            }
        }
    }
}

@Composable
private fun FolderRow(
    label: String,
    folderPath: String,
    onFolderChange: (String) -> Unit,
    onPickFolder: () -> Unit
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically
    ) {
        OutlinedTextField(
            value = folderPath,
            onValueChange = onFolderChange,
            label = { Text(label) },
            singleLine = true,
            modifier = Modifier.weight(1f)
        )
        Spacer(modifier = Modifier.width(8.dp))
        IconButton(
            onClick = onPickFolder,
            modifier = Modifier.size(48.dp)
        ) {
            Icon(
                imageVector = Icons.Rounded.FolderOpen,
                contentDescription = "Escolher pasta"
            )
        }
    }
}

@Composable
private fun DownloadTabScreen(
    folderPath: String,
    onFolderChange: (String) -> Unit,
    onPickFolder: () -> Unit,
    onNotify: (Boolean, String) -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val haptic = LocalHapticFeedback.current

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
        Surface(
            color = MaterialTheme.colorScheme.surfaceContainer,
            shape = RoundedCornerShape(12.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Column(modifier = Modifier.padding(12.dp)) {
                OutlinedTextField(
                    value = urlInput,
                    onValueChange = { urlInput = it },
                    label = { Text("Link da playlist ou música") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                Spacer(modifier = Modifier.height(8.dp))
                FolderRow("Pasta destino", folderPath, onFolderChange, onPickFolder)
                Spacer(modifier = Modifier.height(8.dp))

                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    listOf("320K" to "320 kbps", "192K" to "192 kbps", "128K" to "128 kbps").forEach { (arg, lbl) ->
                        FilterChip(
                            selected = quality == arg,
                            onClick = { quality = arg },
                            label = { Text(lbl) }
                        )
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(
                        selected = cropSquare,
                        onClick = { cropSquare = !cropSquare },
                        label = { Text("Capa 1:1") }
                    )
                    FilterChip(
                        selected = cleanTitle,
                        onClick = { cleanTitle = !cleanTitle },
                        label = { Text("ID3v2.3") }
                    )
                    FilterChip(
                        selected = autoOrganize,
                        onClick = { autoOrganize = !autoOrganize },
                        label = { Text("Auto-data") }
                    )
                }

                Spacer(modifier = Modifier.height(8.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    FilledTonalButton(
                        enabled = !isLoading && !isDownloading,
                        onClick = {
                            isLoading = true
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
                                    onNotify(
                                        false,
                                        "${pl.tracks.size} faixa(s) via ${pl.engineUsed}" +
                                            if (already > 0) " ($already já na pasta)" else ""
                                    )
                                } catch (e: Exception) {
                                    onNotify(true, e.message ?: "falha ao carregar link")
                                } finally {
                                    isLoading = false
                                }
                            }
                        },
                        modifier = Modifier.weight(1f).heightIn(min = 48.dp)
                    ) {
                        Text(if (isLoading) "Buscando..." else "Carregar")
                    }

                    if (isDownloading) {
                        Button(
                            onClick = { YouTubeDownloader.requestCancel() },
                            colors = ButtonDefaults.buttonColors(
                                containerColor = MaterialTheme.colorScheme.error,
                                contentColor = MaterialTheme.colorScheme.onError
                            ),
                            modifier = Modifier.weight(1f).heightIn(min = 48.dp)
                        ) {
                            Text("Cancelar")
                        }
                    } else {
                        val selCount = items.count { it.selected }
                        Button(
                            enabled = selCount > 0 && !isLoading,
                            onClick = {
                                val selectedIndices = items.mapIndexedNotNull { idx, it -> if (it.selected) idx else null }
                                val selectedTracks = selectedIndices.map { items[it].track }
                                isDownloading = true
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
                                    haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                                    onNotify(failed > 0, "$done baixadas, $skipped puladas, $failed falhas.")
                                }
                            },
                            modifier = Modifier.weight(1f).heightIn(min = 48.dp)
                        ) {
                            Text("Baixar ($selCount)")
                        }
                    }
                }
            }
        }

        if (items.isNotEmpty()) {
            Spacer(modifier = Modifier.height(12.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = playlistTitle,
                    style = MaterialTheme.typography.titleSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )
                TextButton(onClick = { items = items.map { it.copy(selected = true) } }) { Text("Todas") }
                TextButton(onClick = { items = items.map { it.copy(selected = !it.alreadyExists) } }) { Text("Faltantes") }
                TextButton(onClick = { items = items.map { it.copy(selected = false) } }) { Text("Nenhuma") }
            }

            LazyColumn(modifier = Modifier.fillMaxWidth().weight(1f)) {
                itemsIndexed(items, key = { _, it -> "${it.track.index}_${it.track.videoId}" }) { idx, item ->
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(min = 56.dp)
                            .clickable(enabled = !isDownloading) {
                                items = items.toMutableList().also {
                                    it[idx] = it[idx].copy(selected = !it[idx].selected)
                                }
                            }
                            .padding(vertical = 4.dp),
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
                        Text(
                            text = "%02d".format(item.track.index),
                            fontFamily = FontFamily.Monospace,
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.width(26.dp)
                        )
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = item.track.title,
                                style = MaterialTheme.typography.bodyMedium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            val sub = buildString {
                                if (item.track.artist.isNotBlank()) append(item.track.artist)
                                if (item.alreadyExists) {
                                    if (isNotEmpty()) append(" / ")
                                    append("já na pasta")
                                }
                            }
                            if (sub.isNotEmpty()) {
                                Text(
                                    text = sub,
                                    style = MaterialTheme.typography.bodySmall,
                                    color = if (item.alreadyExists) MaterialTheme.colorScheme.tertiary else MaterialTheme.colorScheme.onSurfaceVariant,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                            }
                        }
                        Spacer(modifier = Modifier.width(8.dp))
                        when (val st = item.status) {
                            TrackDlStatus.Queued -> item.track.durationText?.let {
                                Text(it, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            is TrackDlStatus.Downloading -> Text(
                                "${(st.progress * 100).toInt()}%",
                                fontFamily = FontFamily.Monospace,
                                style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.primary
                            )
                            TrackDlStatus.Done -> StatusLabel("OK", MaterialTheme.colorScheme.primary)
                            is TrackDlStatus.Skipped -> StatusLabel(st.reason, MaterialTheme.colorScheme.tertiary)
                            is TrackDlStatus.Failed -> StatusLabel("Erro", MaterialTheme.colorScheme.error)
                        }
                    }
                    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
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
    onNotify: (Boolean, String) -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val haptic = LocalHapticFeedback.current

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
        Surface(
            color = MaterialTheme.colorScheme.surfaceContainer,
            shape = RoundedCornerShape(12.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Column(modifier = Modifier.padding(12.dp)) {
                OutlinedTextField(
                    value = playlistUrl,
                    onValueChange = { playlistUrl = it },
                    label = { Text("Link da playlist") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                Spacer(modifier = Modifier.height(8.dp))
                FolderRow("Pasta das músicas", folderPath, onFolderChange, onPickFolder)
                Spacer(modifier = Modifier.height(8.dp))

                Text(
                    text = "Sensibilidade: ${"%.2f".format(cutoff)}",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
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
                        Text("Inverter", style = MaterialTheme.typography.bodySmall)
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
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
                                        }
                                    )
                                }
                            )
                        }
                    }
                }
                Spacer(modifier = Modifier.height(8.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    FilledTonalButton(
                        enabled = !isLoading && !isApplying,
                        onClick = {
                            isLoading = true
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
                                    onNotify(false, "${res.summary.matchedCount}/${pl.tracks.size} músicas correspondidas.")
                                } catch (e: Exception) {
                                    onNotify(true, e.message ?: "falha ao analisar playlist")
                                } finally {
                                    isLoading = false
                                }
                            }
                        },
                        modifier = Modifier.weight(1f).heightIn(min = 48.dp)
                    ) {
                        Text(if (isLoading) "Analisando..." else "Analisar")
                    }

                    Button(
                        enabled = !isLoading && !isApplying && (analysis?.summary?.matchedCount ?: 0) > 0,
                        onClick = {
                            val current = analysis ?: return@Button
                            isApplying = true
                            scope.launch {
                                val (updatedRows, adj, err) = withContext(Dispatchers.IO) {
                                    SongMatcher.applyTimestamps(current.rows)
                                }
                                analysis = current.copy(rows = updatedRows)
                                isApplying = false
                                haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                                onNotify(err > 0, "$adj ajustadas, $err erros.")
                            }
                        },
                        modifier = Modifier.weight(1f).heightIn(min = 48.dp)
                    ) {
                        Text(if (isApplying) "Aplicando..." else "Sincronizar")
                    }
                }
            }
        }

        analysis?.let { res ->
            Spacer(modifier = Modifier.height(12.dp))
            SummaryLine(
                items = listOf(
                    "${res.summary.totalYt}" to "no YouTube",
                    "${res.summary.matchedCount}" to "match",
                    "${res.summary.unmatchedCount}" to "faltam"
                )
            )
            Spacer(modifier = Modifier.height(4.dp))
            val sdf = remember { SimpleDateFormat("dd/MM/yy HH:mm", Locale.getDefault()) }
            LazyColumn(modifier = Modifier.fillMaxWidth().weight(1f)) {
                items(res.rows, key = { it.playlistIndex }) { row ->
                    Row(
                        modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            "%02d".format(row.playlistIndex),
                            fontFamily = FontFamily.Monospace,
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.width(26.dp)
                        )
                        Column(modifier = Modifier.weight(1f)) {
                            Text(row.ytTitle, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(
                                row.matchedFile?.fileName ?: "não encontrado",
                                style = MaterialTheme.typography.bodySmall,
                                color = if (row.matchedFile != null) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                        Spacer(modifier = Modifier.width(8.dp))
                        Column(horizontalAlignment = Alignment.End) {
                            if (row.matchedFile != null) {
                                Text(
                                    "${(row.score * 100).toInt()}%",
                                    fontFamily = FontFamily.Monospace,
                                    style = MaterialTheme.typography.labelMedium,
                                    color = MaterialTheme.colorScheme.primary
                                )
                                row.plannedTimeMillis?.let {
                                    Text(sdf.format(Date(it)), fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                            }
                            if (row.appliedOk == true) StatusLabel("Aplicado", MaterialTheme.colorScheme.primary)
                            else if (row.appliedOk == false) StatusLabel("Erro", MaterialTheme.colorScheme.error)
                        }
                    }
                    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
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
    onNotify: (Boolean, String) -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val haptic = LocalHapticFeedback.current

    var filterMode by remember { mutableStateOf(EnrichFilterMode.MISSING_ONLY) }
    var embedCover by remember { mutableStateOf(true) }
    var overwrite by remember { mutableStateOf(false) }
    var isScanning by remember { mutableStateOf(false) }
    var isApplying by remember { mutableStateOf(false) }
    var progress by remember { mutableStateOf(Triple(0, 0, "")) }
    var items by remember { mutableStateOf<List<EnrichUiItem>>(emptyList()) }

    Column(modifier = Modifier.fillMaxSize()) {
        Surface(
            color = MaterialTheme.colorScheme.surfaceContainer,
            shape = RoundedCornerShape(12.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Column(modifier = Modifier.padding(12.dp)) {
                FolderRow("Pasta dos MP3s", folderPath, onFolderChange, onPickFolder)
                Spacer(modifier = Modifier.height(8.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(
                        selected = filterMode == EnrichFilterMode.MISSING_ONLY,
                        onClick = {
                            filterMode = if (filterMode == EnrichFilterMode.MISSING_ONLY) EnrichFilterMode.ALL_MP3 else EnrichFilterMode.MISSING_ONLY
                        },
                        label = { Text(if (filterMode == EnrichFilterMode.MISSING_ONLY) "Só sem tags" else "Todos") }
                    )
                    FilterChip(selected = embedCover, onClick = { embedCover = !embedCover }, label = { Text("Capa 1:1") })
                    FilterChip(selected = overwrite, onClick = { overwrite = !overwrite }, label = { Text("Sobrescrever") })
                }
                Spacer(modifier = Modifier.height(8.dp))
                val busy = isScanning || isApplying
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    if (busy) {
                        Button(
                            onClick = { MetadataEnricher.cancelRequested = true },
                            colors = ButtonDefaults.buttonColors(
                                containerColor = MaterialTheme.colorScheme.error,
                                contentColor = MaterialTheme.colorScheme.onError
                            ),
                            modifier = Modifier.weight(1f).heightIn(min = 48.dp)
                        ) { Text("Cancelar") }
                    } else {
                        FilledTonalButton(
                            onClick = {
                                isScanning = true
                                progress = Triple(0, 0, "")
                                scope.launch {
                                    try {
                                        val found = MetadataEnricher.scanAndFetch(File(folderPath), filterMode) { d, t, name ->
                                            progress = Triple(d, t, name)
                                        }
                                        items = found
                                        val online = found.count { it.found != null && it.found.source != "Arquivo" }
                                        onNotify(
                                            false,
                                            if (found.isEmpty()) "Nenhum MP3 sem metadados nessa pasta."
                                            else "${found.size} analisados, $online encontrados online."
                                        )
                                    } catch (e: Exception) {
                                        onNotify(true, e.message ?: "falha ao buscar metadados")
                                    } finally {
                                        isScanning = false
                                    }
                                }
                            },
                            modifier = Modifier.weight(1f).heightIn(min = 48.dp)
                        ) { Text("Buscar") }
                    }

                    val selCount = items.count { it.selected && it.found != null }
                    Button(
                        enabled = !busy && selCount > 0,
                        onClick = {
                            isApplying = true
                            progress = Triple(0, selCount, "Gravando ID3v2.3...")
                            scope.launch {
                                val (updatedList, okCount, errCount) = MetadataEnricher.applySelected(
                                    context, items, embedCover, overwrite
                                ) { d, t -> progress = Triple(d, t, "Gravando...") }
                                items = updatedList
                                isApplying = false
                                haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                                onNotify(errCount > 0, "ID3v2.3 salvo: $okCount atualizadas, $errCount erros.")
                            }
                        },
                        modifier = Modifier.weight(1f).heightIn(min = 48.dp)
                    ) { Text("Aplicar ($selCount)") }
                }
                if (busy && progress.second > 0) {
                    Spacer(modifier = Modifier.height(8.dp))
                    LinearProgressIndicator(
                        progress = { progress.first.toFloat() / progress.second.toFloat() },
                        modifier = Modifier.fillMaxWidth()
                    )
                    Text(
                        "${progress.first}/${progress.second} ${progress.third}",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            }
        }

        if (items.isNotEmpty()) {
            Spacer(modifier = Modifier.height(8.dp))
            Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("${items.size} faixa(s)", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
                TextButton(onClick = { items = items.map { it.copy(selected = it.found != null) } }) { Text("Todas") }
                TextButton(onClick = { items = items.map { it.copy(selected = false) } }) { Text("Nenhuma") }
            }
            LazyColumn(modifier = Modifier.fillMaxWidth().weight(1f)) {
                itemsIndexed(items, key = { _, it -> it.file.absolutePath }) { idx, item ->
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(min = 56.dp)
                            .clickable(enabled = !isScanning && !isApplying && item.found != null) {
                                items = items.toMutableList().also {
                                    it[idx] = it[idx].copy(selected = !it[idx].selected)
                                }
                            }
                            .padding(vertical = 4.dp),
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
                            Text(item.fileName, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            val found = item.found
                            if (found != null) {
                                val yr = found.year?.let { " ($it)" }.orEmpty()
                                val desc = buildString {
                                    if (found.artist.isNotBlank()) append("${found.artist} - ")
                                    append(found.title)
                                    if (found.album.isNotBlank()) append(" / ${found.album}")
                                    append(yr)
                                }
                                Text(desc, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            } else {
                                Text(item.current.missingSummary(), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.tertiary)
                            }
                        }
                        Spacer(modifier = Modifier.width(8.dp))
                        when {
                            item.appliedOk == true -> StatusLabel("Salvo", MaterialTheme.colorScheme.primary)
                            item.appliedOk == false -> StatusLabel("Erro", MaterialTheme.colorScheme.error)
                            item.found != null -> {
                                val c = when {
                                    item.found.confidence >= 0.80 && item.found.source != "Arquivo" -> MaterialTheme.colorScheme.primary
                                    item.found.confidence >= 0.65 && item.found.source != "Arquivo" -> MaterialTheme.colorScheme.onSurfaceVariant
                                    else -> MaterialTheme.colorScheme.tertiary
                                }
                                StatusLabel("${item.found.source} ${(item.found.confidence * 100).toInt()}%", c)
                            }
                            else -> StatusLabel("N/D", MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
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
    onNotify: (Boolean, String) -> Unit
) {
    val scope = rememberCoroutineScope()
    val haptic = LocalHapticFeedback.current
    var isScanning by remember { mutableStateOf(false) }
    var progress by remember { mutableStateOf(0 to 0) }
    var report by remember { mutableStateOf<AndroidHealthReport?>(null) }

    Column(modifier = Modifier.fillMaxSize()) {
        Surface(
            color = MaterialTheme.colorScheme.surfaceContainer,
            shape = RoundedCornerShape(12.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Column(modifier = Modifier.padding(12.dp)) {
                FolderRow("Pasta para verificar", folderPath, onFolderChange, onPickFolder)
                Spacer(modifier = Modifier.height(8.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Button(
                        enabled = !isScanning,
                        onClick = {
                            isScanning = true
                            progress = 0 to 0
                            scope.launch {
                                try {
                                    val res = AudioHealthChecker.scanFolder(File(folderPath)) { d, t ->
                                        progress = d to t
                                    }
                                    report = res
                                    haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                                    onNotify(res.corruptedCount > 0, "${res.total} arquivos, ${res.corruptedCount} corrompidos.")
                                } catch (e: Exception) {
                                    onNotify(true, e.message ?: "falha ao verificar pasta")
                                } finally {
                                    isScanning = false
                                }
                            }
                        },
                        modifier = Modifier.weight(1f).heightIn(min = 48.dp)
                    ) {
                        Text(if (isScanning) "Escaneando..." else "Escanear pasta")
                    }

                    val corrCount = report?.corruptedCount ?: 0
                    if (corrCount > 0) {
                        FilledTonalButton(
                            onClick = {
                                val r = report ?: return@FilledTonalButton
                                scope.launch {
                                    val (moved, err) = AudioHealthChecker.quarantineCorrupted(r.entries, r.folder)
                                    val remaining = r.entries.filter { it.status != AndroidHealthStatus.CORRUPTED }
                                    report = r.copy(entries = remaining, total = remaining.size, corruptedCount = 0)
                                    onNotify(err > 0, "$moved movidos para _Corrompidos ($err erros).")
                                }
                            },
                            modifier = Modifier.heightIn(min = 48.dp)
                        ) {
                            Text("Quarentena ($corrCount)")
                        }
                    }
                }
                if (isScanning && progress.second > 0) {
                    Spacer(modifier = Modifier.height(8.dp))
                    LinearProgressIndicator(
                        progress = { progress.first.toFloat() / progress.second.toFloat() },
                        modifier = Modifier.fillMaxWidth()
                    )
                    Text("${progress.first}/${progress.second}", fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }

        report?.let { r ->
            Spacer(modifier = Modifier.height(12.dp))
            SummaryLine(
                items = listOf(
                    "${r.total}" to "total",
                    "${r.okCount}" to "íntegros",
                    "${r.warningCount}" to "avisos",
                    "${r.corruptedCount}" to "corrompidos"
                )
            )
            Spacer(modifier = Modifier.height(4.dp))
            LazyColumn(modifier = Modifier.fillMaxWidth().weight(1f)) {
                items(r.entries, key = { it.file.absolutePath }) { e ->
                    val badgeColor = when (e.status) {
                        AndroidHealthStatus.OK -> MaterialTheme.colorScheme.primary
                        AndroidHealthStatus.WARNING -> MaterialTheme.colorScheme.tertiary
                        AndroidHealthStatus.CORRUPTED -> MaterialTheme.colorScheme.error
                    }
                    val badgeLabel = when (e.status) {
                        AndroidHealthStatus.OK -> "Íntegro"
                        AndroidHealthStatus.WARNING -> "Aviso"
                        AndroidHealthStatus.CORRUPTED -> "Corromp."
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(e.fileName, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(
                                text = if (e.issues.isEmpty()) "Arquivo íntegro" else e.issues.joinToString(", "),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                        Spacer(modifier = Modifier.width(8.dp))
                        StatusLabel(badgeLabel, badgeColor)
                    }
                    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                }
            }
        }
    }
}

@Composable
private fun SummaryLine(items: List<Pair<String, String>>) {
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        items.forEach { (num, lbl) ->
            Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(num, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                Text(lbl, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

@Composable
private fun PermissionCard(onAllow: () -> Unit) {
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        shape = RoundedCornerShape(12.dp),
        modifier = Modifier.fillMaxWidth()
    ) {
        Row(
            modifier = Modifier.padding(12.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                text = "Permita acesso aos arquivos para baixar e organizar MP3s.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurface,
                modifier = Modifier.weight(1f)
            )
            Spacer(modifier = Modifier.width(8.dp))
            Button(onClick = onAllow, modifier = Modifier.heightIn(min = 48.dp)) {
                Text("Permitir")
            }
        }
    }
}

@Composable
private fun StatusLabel(text: String, color: Color) {
    Text(
        text = text,
        style = MaterialTheme.typography.labelSmall,
        fontWeight = FontWeight.SemiBold,
        color = color
    )
}
