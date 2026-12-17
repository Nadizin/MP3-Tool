package com.nadizin.organizadormp3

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
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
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
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

private val BgMain = Color(0xFF101218)
private val BgCard = Color(0xFF181B23)
private val BgElevated = Color(0xFF202430)
private val BorderSubtle = Color(0xFF2C3240)
private val AccentGreen = Color(0xFF22C55E)
private val AccentBlue = Color(0xFF38BDF8)
private val AccentAmber = Color(0xFFF59E0B)
private val AccentRed = Color(0xFFEF4444)
private val TextPrimary = Color(0xFFF0F4FA)
private val TextMuted = Color(0xFF94A3B8)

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
                OrganizadorScreen()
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

@Composable
fun OrganizadorScreen() {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()

    var hasPermission by remember { mutableStateOf(hasAllFilesPermission()) }
    var playlistUrl by remember { mutableStateOf("") }
    var folderPath by remember {
        mutableStateOf(
            Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC)?.absolutePath
                ?: "/storage/emulated/0/Music"
        )
    }
    var cutoff by remember { mutableFloatStateOf(0.60f) }
    var spacing by remember { mutableStateOf(SpacingMode.DAYS) }
    var reverseOrder by remember { mutableStateOf(false) }

    var isLoading by remember { mutableStateOf(false) }
    var statusMsg by remember { mutableStateOf<Pair<Boolean, String>?>(null) }

    var playlistCache by remember { mutableStateOf<PlaylistResult?>(null) }
    var filesCache by remember { mutableStateOf<List<LocalAudioFile>?>(null) }
    var analysis by remember { mutableStateOf<AnalysisResult?>(null) }

    val folderPicker = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocumentTree()
    ) { uri ->
        if (uri != null) {
            treeUriToFilePath(uri)?.let { folderPath = it }
        }
    }

    fun recompute() {
        val pl = playlistCache ?: return
        val fl = filesCache ?: return
        analysis = SongMatcher.analyzeMatches(pl.tracks, fl, cutoff.toDouble(), spacing, reverseOrder)
    }

    Surface(modifier = Modifier.fillMaxSize(), color = BgMain) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(16.dp)
        ) {
            Text(
                text = "Organizador de MP3",
                fontSize = 22.sp,
                fontWeight = FontWeight.Bold,
                color = TextPrimary
            )
            Text(
                text = "Sincronize a ordem dos seus MP3s com playlists do YouTube",
                fontSize = 12.sp,
                color = TextMuted
            )

            Spacer(modifier = Modifier.height(12.dp))

            if (!hasPermission && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(AccentAmber.copy(alpha = 0.14f), RoundedCornerShape(10.dp))
                        .border(1.dp, AccentAmber.copy(alpha = 0.5f), RoundedCornerShape(10.dp))
                        .padding(12.dp)
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween
                    ) {
                        Text(
                            text = "Para alterar a data dos arquivos no Android 11+, permita o acesso aos arquivos.",
                            color = AccentAmber,
                            fontSize = 12.sp,
                            modifier = Modifier.weight(1f)
                        )
                        Spacer(modifier = Modifier.width(8.dp))
                        Button(
                            onClick = {
                                val intent = Intent(
                                    Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                                    Uri.parse("package:${context.packageName}")
                                )
                                context.startActivity(intent)
                                hasPermission = hasAllFilesPermission()
                            },
                            colors = ButtonDefaults.buttonColors(containerColor = AccentAmber)
                        ) {
                            Text("Permitir", color = Color.Black, fontWeight = FontWeight.Bold)
                        }
                    }
                }
                Spacer(modifier = Modifier.height(10.dp))
            }

            // Card de entradas
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(BgCard, RoundedCornerShape(12.dp))
                    .border(1.dp, BorderSubtle, RoundedCornerShape(12.dp))
                    .padding(14.dp)
            ) {
                OutlinedTextField(
                    value = playlistUrl,
                    onValueChange = { playlistUrl = it },
                    label = { Text("Link da Playlist (YouTube / YT Music)") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )

                Spacer(modifier = Modifier.height(8.dp))

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    OutlinedTextField(
                        value = folderPath,
                        onValueChange = { folderPath = it },
                        label = { Text("Pasta das Músicas") },
                        singleLine = true,
                        modifier = Modifier.weight(1f)
                    )
                    Spacer(modifier = Modifier.width(8.dp))
                    Button(
                        onClick = { folderPicker.launch(null) },
                        colors = ButtonDefaults.buttonColors(containerColor = BgElevated)
                    ) {
                        Text("Pasta", color = TextPrimary)
                    }
                }

                Spacer(modifier = Modifier.height(8.dp))

                Text(
                    text = "Sensibilidade: ${"%.2f".format(cutoff)}",
                    color = TextMuted,
                    fontSize = 12.sp
                )
                Slider(
                    value = cutoff,
                    onValueChange = {
                        cutoff = it
                        recompute()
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
                                recompute()
                            }
                        )
                        Text("Inverter ordem", color = TextMuted, fontSize = 12.sp)
                    }

                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        SpacingMode.entries.forEach { mode ->
                            FilterChip(
                                selected = spacing == mode,
                                onClick = {
                                    spacing = mode
                                    recompute()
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

                Spacer(modifier = Modifier.height(8.dp))

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Button(
                        enabled = !isLoading,
                        onClick = {
                            hasPermission = hasAllFilesPermission()
                            isLoading = true
                            statusMsg = false to "Buscando playlist e escaneando pasta..."
                            scope.launch {
                                try {
                                    val (pl, fl) = withContext(Dispatchers.IO) {
                                        val p = YouTubeFetcher.fetchPlaylist(playlistUrl)
                                        val f = SongMatcher.scanAudioFolder(File(folderPath))
                                        p to f
                                    }
                                    playlistCache = pl
                                    filesCache = fl
                                    recompute()
                                    val m = analysis?.summary?.matchedCount ?: 0
                                    statusMsg = false to "Análise pronta: $m/${pl.tracks.size} correspondidas."
                                } catch (e: Exception) {
                                    statusMsg = true to (e.message ?: "Erro desconhecido")
                                } finally {
                                    isLoading = false
                                }
                            }
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF2563EB)),
                        modifier = Modifier.weight(1f)
                    ) {
                        Text("1. Analisar", fontWeight = FontWeight.Bold, color = Color.White)
                    }

                    Button(
                        enabled = !isLoading && (analysis?.summary?.matchedCount ?: 0) > 0,
                        onClick = {
                            val current = analysis ?: return@Button
                            scope.launch {
                                val (updatedRows, adj, err) = withContext(Dispatchers.IO) {
                                    SongMatcher.applyTimestamps(current.rows)
                                }
                                analysis = current.copy(rows = updatedRows)
                                statusMsg = if (err == 0) {
                                    false to "Sincronizado! $adj músicas ajustadas."
                                } else {
                                    true to "Ajustadas: $adj | Erros: $err (verifique permissão de arquivos)."
                                }
                            }
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = AccentGreen),
                        modifier = Modifier.weight(1f)
                    ) {
                        Text("2. Sincronizar", fontWeight = FontWeight.Bold, color = Color.Black)
                    }
                }
            }

            statusMsg?.let { (isErr, msg) ->
                Spacer(modifier = Modifier.height(8.dp))
                val c = if (isErr) AccentRed else AccentGreen
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(c.copy(alpha = 0.14f), RoundedCornerShape(8.dp))
                        .border(1.dp, c.copy(alpha = 0.45f), RoundedCornerShape(8.dp))
                        .padding(10.dp)
                ) {
                    Text(text = msg, color = c, fontSize = 12.sp)
                }
            }

            analysis?.let { res ->
                Spacer(modifier = Modifier.height(8.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    KpiBox("YouTube", res.summary.totalYt.toString(), TextPrimary, Modifier.weight(1f))
                    KpiBox("Pasta", res.summary.totalFiles.toString(), AccentBlue, Modifier.weight(1f))
                    KpiBox("Match", res.summary.matchedCount.toString(), AccentGreen, Modifier.weight(1f))
                    KpiBox("Faltam", res.summary.unmatchedCount.toString(), AccentAmber, Modifier.weight(1f))
                }

                Spacer(modifier = Modifier.height(8.dp))

                val sdf = remember { SimpleDateFormat("dd/MM/yy HH:mm", Locale.getDefault()) }
                LazyColumn(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f)
                        .background(BgCard, RoundedCornerShape(12.dp))
                        .border(1.dp, BorderSubtle, RoundedCornerShape(12.dp))
                        .padding(8.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    items(res.rows) { row ->
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .background(BgElevated, RoundedCornerShape(8.dp))
                                .padding(horizontal = 10.dp, vertical = 8.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Text(
                                text = "${row.playlistIndex}.",
                                color = TextMuted,
                                fontSize = 12.sp,
                                modifier = Modifier.width(30.dp)
                            )
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = row.ytTitle,
                                    color = TextPrimary,
                                    fontSize = 13.sp,
                                    fontWeight = FontWeight.Medium,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                                Text(
                                    text = row.matchedFile?.fileName ?: "não encontrado",
                                    color = if (row.matchedFile != null) AccentBlue else AccentRed,
                                    fontSize = 11.sp,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                            }
                            Column(horizontalAlignment = Alignment.End) {
                                if (row.matchedFile != null) {
                                    Text(
                                        text = "${(row.score * 100).toInt()}%",
                                        color = AccentGreen,
                                        fontSize = 11.sp,
                                        fontWeight = FontWeight.Bold
                                    )
                                    row.plannedTimeMillis?.let {
                                        Text(
                                            text = sdf.format(Date(it)),
                                            color = TextMuted,
                                            fontSize = 10.sp
                                        )
                                    }
                                }
                                if (row.appliedOk == true) {
                                    Text("Aplicado", color = AccentGreen, fontSize = 10.sp)
                                } else if (row.appliedOk == false) {
                                    Text("Erro", color = AccentRed, fontSize = 10.sp)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun KpiBox(label: String, value: String, color: Color, modifier: Modifier = Modifier) {
    Column(
        modifier = modifier
            .background(BgCard, RoundedCornerShape(8.dp))
            .border(1.dp, BorderSubtle, RoundedCornerShape(8.dp))
            .padding(8.dp),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Text(text = label, color = TextMuted, fontSize = 10.sp)
        Text(text = value, color = color, fontSize = 16.sp, fontWeight = FontWeight.Bold)
    }
}
