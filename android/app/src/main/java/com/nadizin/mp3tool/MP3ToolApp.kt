package com.nadizin.mp3tool

import android.app.Application
import android.content.Context
import android.util.Log
import com.yausername.ffmpeg.FFmpeg
import com.yausername.youtubedl_android.YoutubeDL
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

class MP3ToolApp : Application() {
    override fun onCreate() {
        super.onCreate()
        instance = this
        appScope.launch {
            ensureEnginesInitialized(this@MP3ToolApp)
            maybeAutoUpdateYtDlp(this@MP3ToolApp)
        }
    }

    companion object {
        private const val TAG = "MP3Tool"
        private const val PREFS_NAME = "mp3tool_prefs"
        private const val KEY_LAST_UPDATE = "ytdlp_last_update_ms"
        private const val DAY_MS = 24L * 60L * 60L * 1000L

        @Volatile
        private var instance: MP3ToolApp? = null

        private val appScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
        private val initMutex = Mutex()

        @Volatile
        var enginesReady: Boolean = false
            private set

        @Volatile
        var initError: String? = null
            private set

        @Volatile
        var ytdlpVersion: String? = null
            private set

        private val initDeferred = CompletableDeferred<Boolean>()

        suspend fun ensureEnginesInitialized(context: Context): Boolean {
            if (enginesReady) return true
            return initMutex.withLock {
                if (enginesReady) return@withLock true
                withContext(Dispatchers.IO) {
                    try {
                        YoutubeDL.getInstance().init(context.applicationContext)
                        FFmpeg.getInstance().init(context.applicationContext)
                        ytdlpVersion = try {
                            YoutubeDL.getInstance().version(context.applicationContext)
                        } catch (_: Exception) {
                            null
                        }
                        enginesReady = true
                        initError = null
                        if (!initDeferred.isCompleted) initDeferred.complete(true)
                        true
                    } catch (e: Exception) {
                        Log.e(TAG, "Falha ao inicializar youtubedl-android / ffmpeg", e)
                        initError = e.message ?: "Erro ao inicializar motor yt-dlp"
                        if (!initDeferred.isCompleted) initDeferred.complete(false)
                        false
                    }
                }
            }
        }

        suspend fun maybeAutoUpdateYtDlp(context: Context) {
            if (!enginesReady) return
            val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            val last = prefs.getLong(KEY_LAST_UPDATE, 0L)
            if (System.currentTimeMillis() - last < DAY_MS) return
            runCatching {
                updateYtDlp(context, force = false)
            }
        }

        suspend fun updateYtDlp(context: Context, force: Boolean): Result<String> {
            return withContext(Dispatchers.IO) {
                try {
                    val ok = ensureEnginesInitialized(context)
                    if (!ok) {
                        return@withContext Result.failure(
                            IllegalStateException(initError ?: "Motor yt-dlp indisponível")
                        )
                    }
                    val status = YoutubeDL.getInstance().updateYoutubeDL(
                        context.applicationContext,
                        YoutubeDL.UpdateChannel.STABLE
                    )
                    val ver = try {
                        YoutubeDL.getInstance().version(context.applicationContext)
                    } catch (_: Exception) {
                        null
                    }
                    if (!ver.isNullOrBlank()) ytdlpVersion = ver
                    context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
                        .edit()
                        .putLong(KEY_LAST_UPDATE, System.currentTimeMillis())
                        .apply()
                    val label = when {
                        !ver.isNullOrBlank() -> "yt-dlp $ver ($status)"
                        else -> "Status: $status"
                    }
                    Result.success(label)
                } catch (e: Exception) {
                    if (force) {
                        Result.failure(e)
                    } else {
                        Result.success(ytdlpVersion ?: "Motor pronto")
                    }
                }
            }
        }
    }
}
