use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use reqwest::blocking::Client;
use serde_json::Value;

use crate::youtube::{clean_channel_name, PlaylistResult, PlaylistTrack};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
pub const CREATE_NO_WINDOW: u32 = 0x08000000;

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct EngineStatus {
    pub ytdlp_installed: bool,
    pub ytdlp_version: Option<String>,
    pub ytdlp_path: PathBuf,
    pub ffmpeg_installed: bool,
    pub ffmpeg_path: Option<PathBuf>,
    pub ffmpeg_is_system: bool,
}

pub fn app_data_dir() -> PathBuf {
    let base = dirs::data_local_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("MP3Tool")
}

fn legacy_data_dir() -> PathBuf {
    let base = dirs::data_local_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("OrganizadorMP3")
}

pub fn ytdlp_binary_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    let name = "yt-dlp.exe";
    #[cfg(not(target_os = "windows"))]
    let name = "yt-dlp";
    app_data_dir().join(name)
}

pub fn managed_ffmpeg_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    let name = "ffmpeg.exe";
    #[cfg(not(target_os = "windows"))]
    let name = "ffmpeg";
    app_data_dir().join(name)
}

pub fn hidden_command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Migra `yt-dlp` da pasta antiga `OrganizadorMP3` para `MP3Tool` se necessário.
fn migrate_legacy_ytdlp_if_needed() {
    let dest = ytdlp_binary_path();
    if dest.is_file() {
        return;
    }
    #[cfg(target_os = "windows")]
    let name = "yt-dlp.exe";
    #[cfg(not(target_os = "windows"))]
    let name = "yt-dlp";
    let old = legacy_data_dir().join(name);
    if old.is_file() {
        if let Some(parent) = dest.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::copy(&old, &dest);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(0o755));
        }
    }
}

/// Encontra `ffmpeg` local (gerenciado pelo MP3 Tool) ou no `PATH` do sistema.
pub fn find_ffmpeg() -> Option<(PathBuf, bool)> {
    let managed = managed_ffmpeg_path();
    if managed.is_file() {
        return Some((managed, false));
    }

    let probe = if cfg!(target_os = "windows") {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(probe);
            if candidate.is_file() {
                return Some((candidate, true));
            }
        }
    }

    // Verifica via execução simples como fallback
    let mut cmd = Command::new(probe);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    if let Ok(out) = cmd.arg("-version").output() {
        if out.status.success() {
            return Some((PathBuf::from(probe), true));
        }
    }

    None
}

/// Obtém o status completo dos motores (`yt-dlp` + `ffmpeg`).
/// ATENÇÃO: executar apenas em thread de background (roda `--version`).
pub fn get_status_blocking() -> EngineStatus {
    migrate_legacy_ytdlp_if_needed();
    let ytdlp_path = ytdlp_binary_path();
    let ytdlp_installed = ytdlp_path.is_file();
    let ytdlp_version = if ytdlp_installed {
        read_ytdlp_version(&ytdlp_path)
    } else {
        None
    };

    let (ffmpeg_installed, ffmpeg_path, ffmpeg_is_system) = match find_ffmpeg() {
        Some((p, is_sys)) => (true, Some(p), is_sys),
        None => (false, None, false),
    };

    EngineStatus {
        ytdlp_installed,
        ytdlp_version,
        ytdlp_path,
        ffmpeg_installed,
        ffmpeg_path,
        ffmpeg_is_system,
    }
}

fn read_ytdlp_version(path: &Path) -> Option<String> {
    let out = hidden_command(path).arg("--version").output().ok()?;
    if out.status.success() {
        let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !v.is_empty() {
            return Some(v);
        }
    }
    None
}

fn needs_periodic_check(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return true;
    };
    let Ok(modified) = meta.modified() else {
        return true;
    };
    let elapsed = SystemTime::now()
        .duration_since(modified)
        .unwrap_or(Duration::from_secs(0));
    elapsed > Duration::from_secs(24 * 60 * 60)
}

/// Garante que o `yt-dlp` esteja instalado e atualizado.
/// Se `force` for false, só verifica atualização se não existir ou se tiver mais de 24h.
pub fn ensure_or_update_ytdlp(force: bool) -> Result<EngineStatus, String> {
    migrate_legacy_ytdlp_if_needed();
    let path = ytdlp_binary_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Erro ao criar pasta de dados: {}", e))?;
    }

    if path.is_file() {
        if !force && !needs_periodic_check(&path) {
            return Ok(get_status_blocking());
        }
        if let Ok(out) = hidden_command(&path).arg("-U").output() {
            if out.status.success() {
                return Ok(get_status_blocking());
            }
        }
        if !force {
            return Ok(get_status_blocking());
        }
    }

    download_latest_ytdlp(&path)?;
    Ok(get_status_blocking())
}

fn download_latest_ytdlp(dest: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let url = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
    #[cfg(target_os = "linux")]
    let url = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux";
    #[cfg(target_os = "macos")]
    let url = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos";

    let client = Client::builder()
        .user_agent("MP3Tool/2.0")
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| format!("Erro ao criar cliente HTTP: {}", e))?;

    let bytes = client
        .get(url)
        .send()
        .map_err(|e| format!("Erro ao baixar yt-dlp: {}", e))?
        .error_for_status()
        .map_err(|e| format!("Falha no download do yt-dlp: {}", e))?
        .bytes()
        .map_err(|e| format!("Erro ao ler binário do yt-dlp: {}", e))?;

    let tmp_path = dest.with_extension("tmp");
    fs::write(&tmp_path, &bytes)
        .map_err(|e| format!("Erro ao salvar yt-dlp temporário: {}", e))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o755));
    }

    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
    fs::rename(&tmp_path, dest).map_err(|e| format!("Erro ao instalar yt-dlp: {}", e))?;
    Ok(())
}

/// Garante que o `ffmpeg` esteja disponível localmente (pasta MP3Tool ou PATH).
/// Caso não exista, baixa automaticamente da build oficial do yt-dlp/FFmpeg-Builds.
pub fn ensure_ffmpeg<F>(mut progress_cb: F) -> Result<PathBuf, String>
where
    F: FnMut(f32, &str),
{
    if let Some((path, _)) = find_ffmpeg() {
        return Ok(path);
    }

    let dir = app_data_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Erro ao criar pasta de dados: {}", e))?;
    let dest = managed_ffmpeg_path();

    progress_cb(0.0, "Baixando FFmpeg (primeira vez)...");

    #[cfg(target_os = "windows")]
    {
        let url = "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip";
        let archive_path = dir.join("ffmpeg-download.zip");
        download_file_with_progress(url, &archive_path, |p| {
            progress_cb(p * 0.85, &format!("Baixando FFmpeg... {:.0}%", p * 100.0));
        })?;
        progress_cb(0.88, "Extraindo ffmpeg.exe...");
        extract_ffmpeg_from_zip(&archive_path, &dest)?;
        let _ = fs::remove_file(&archive_path);
    }

    #[cfg(target_os = "linux")]
    {
        let url = "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linux64-gpl.tar.xz";
        let archive_path = dir.join("ffmpeg-download.tar.xz");
        download_file_with_progress(url, &archive_path, |p| {
            progress_cb(p * 0.85, &format!("Baixando FFmpeg... {:.0}%", p * 100.0));
        })?;
        progress_cb(0.88, "Extraindo ffmpeg...");
        extract_ffmpeg_from_tar_xz(&archive_path, &dest)?;
        let _ = fs::remove_file(&archive_path);
    }

    #[cfg(target_os = "macos")]
    {
        return Err(
            "Instale o ffmpeg via Homebrew (`brew install ffmpeg`) no macOS.".to_string(),
        );
    }

    progress_cb(1.0, "FFmpeg pronto!");
    Ok(dest)
}

fn download_file_with_progress<F>(url: &str, dest: &Path, mut on_progress: F) -> Result<(), String>
where
    F: FnMut(f32),
{
    let client = Client::builder()
        .user_agent("MP3Tool/2.0")
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|e| format!("Erro ao criar cliente HTTP: {}", e))?;

    let mut resp = client
        .get(url)
        .send()
        .map_err(|e| format!("Erro ao conectar ao servidor: {}", e))?
        .error_for_status()
        .map_err(|e| format!("Erro no download do FFmpeg: {}", e))?;

    let total = resp.content_length().unwrap_or(0);
    let mut out = File::create(dest).map_err(|e| format!("Erro ao criar arquivo temporário: {}", e))?;

    let mut buf = [0u8; 64 * 1024];
    let mut downloaded: u64 = 0;
    let mut last_pct: i32 = -1;

    loop {
        let n = resp
            .read(&mut buf)
            .map_err(|e| format!("Erro durante download: {}", e))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])
            .map_err(|e| format!("Erro ao gravar download: {}", e))?;
        downloaded += n as u64;
        if total > 0 {
            let frac = (downloaded as f32 / total as f32).clamp(0.0, 1.0);
            let pct_i = (frac * 100.0) as i32;
            if pct_i != last_pct {
                last_pct = pct_i;
                on_progress(frac);
            }
        }
    }
    out.flush()
        .map_err(|e| format!("Erro ao finalizar arquivo: {}", e))?;
    Ok(())
}

#[cfg(target_os = "windows")]
fn extract_ffmpeg_from_zip(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let file = File::open(zip_path).map_err(|e| format!("Erro ao abrir zip do FFmpeg: {}", e))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("Arquivo zip inválido: {}", e))?;

    let mut target_index = None;
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            let name = entry.name().replace('\\', "/");
            if name.ends_with("/bin/ffmpeg.exe") || name == "ffmpeg.exe" {
                target_index = Some(i);
                break;
            }
        }
    }

    let idx = target_index
        .ok_or_else(|| "ffmpeg.exe não encontrado dentro do pacote baixado.".to_string())?;
    let mut entry = archive
        .by_index(idx)
        .map_err(|e| format!("Erro ao ler entrada do zip: {}", e))?;

    let tmp = dest.with_extension("tmp");
    let mut out = File::create(&tmp).map_err(|e| format!("Erro ao extrair ffmpeg.exe: {}", e))?;
    io::copy(&mut entry, &mut out).map_err(|e| format!("Erro ao copiar ffmpeg.exe: {}", e))?;
    drop(out);

    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
    fs::rename(&tmp, dest).map_err(|e| format!("Erro ao salvar ffmpeg.exe: {}", e))?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn extract_ffmpeg_from_tar_xz(tar_path: &Path, dest: &Path) -> Result<(), String> {
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    let extract_dir = parent.join("_ffmpeg_extract");
    let _ = fs::remove_dir_all(&extract_dir);
    fs::create_dir_all(&extract_dir)
        .map_err(|e| format!("Erro ao criar pasta temporária: {}", e))?;

    let status = Command::new("tar")
        .args([
            "-xJf",
            &tar_path.to_string_lossy(),
            "-C",
            &extract_dir.to_string_lossy(),
            "--wildcards",
            "*/bin/ffmpeg",
        ])
        .status()
        .map_err(|e| format!("Erro ao executar tar: {}", e))?;

    if !status.success() {
        let _ = fs::remove_dir_all(&extract_dir);
        return Err("Falha ao extrair ffmpeg do tar.xz.".to_string());
    }

    let mut found = None;
    for entry in fs::read_dir(&extract_dir).map_err(|e| e.to_string())?.flatten() {
        let cand = entry.path().join("bin").join("ffmpeg");
        if cand.is_file() {
            found = Some(cand);
            break;
        }
    }

    let src = found.ok_or_else(|| "Binário ffmpeg não encontrado no pacote.".to_string())?;
    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
    fs::rename(&src, dest)
        .or_else(|_| fs::copy(&src, dest).map(|_| ()))
        .map_err(|e| format!("Erro ao instalar ffmpeg: {}", e))?;

    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(dest, fs::Permissions::from_mode(0o755));
    let _ = fs::remove_dir_all(&extract_dir);
    Ok(())
}

/// Busca playlist ou vídeo único via `yt-dlp`, com auto-cura (força update e tenta de novo).
pub fn fetch_via_ytdlp(url: &str) -> Result<PlaylistResult, String> {
    let status = ensure_or_update_ytdlp(false)?;
    if !status.ytdlp_installed {
        return Err("yt-dlp não está disponível.".into());
    }

    match run_ytdlp_json(&status.ytdlp_path, url) {
        Ok(res) => Ok(res),
        Err(first_err) => {
            let _ = ensure_or_update_ytdlp(true);
            run_ytdlp_json(&status.ytdlp_path, url).map_err(|second_err| {
                format!(
                    "Falha no yt-dlp mesmo após auto-atualização.\n1ª tentativa: {}\n2ª tentativa: {}",
                    first_err, second_err
                )
            })
        }
    }
}

fn entry_to_track(entry: &Value, index: usize) -> Option<PlaylistTrack> {
    let title = entry
        .get("title")
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if title.is_empty() || title == "[Private video]" || title == "[Deleted video]" {
        return None;
    }

    let video_id = entry
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let url = entry
        .get("webpage_url")
        .or_else(|| entry.get("url"))
        .and_then(|v| v.as_str())
        .map(|s| {
            if s.starts_with("http") {
                s.to_string()
            } else if !video_id.is_empty() {
                format!("https://www.youtube.com/watch?v={}", video_id)
            } else {
                s.to_string()
            }
        })
        .unwrap_or_else(|| {
            if !video_id.is_empty() {
                format!("https://www.youtube.com/watch?v={}", video_id)
            } else {
                String::new()
            }
        });

    let artist = entry
        .get("artist")
        .or_else(|| entry.get("uploader"))
        .or_else(|| entry.get("channel"))
        .and_then(|a| a.as_str())
        .map(clean_channel_name)
        .unwrap_or_default();

    let duration_secs = entry
        .get("duration")
        .and_then(|d| d.as_f64())
        .map(|d| d.round().max(0.0) as u64);

    let thumbnail_url = entry
        .get("thumbnail")
        .and_then(|t| t.as_str())
        .map(|s| s.to_string())
        .or_else(|| {
            entry
                .get("thumbnails")
                .and_then(|t| t.as_array())
                .and_then(|arr| arr.last())
                .and_then(|obj| obj.get("url"))
                .and_then(|u| u.as_str())
                .map(|s| s.to_string())
        });

    Some(PlaylistTrack {
        index,
        video_id,
        url,
        title,
        artist,
        duration_secs,
        thumbnail_url,
    })
}

fn run_ytdlp_json(bin: &Path, url: &str) -> Result<PlaylistResult, String> {
    let out = hidden_command(bin)
        .args(["--flat-playlist", "-J", "--no-warnings", url])
        .output()
        .map_err(|e| format!("Erro ao executar yt-dlp: {}", e))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("yt-dlp saiu com código {}", out.status)
        } else {
            stderr
        });
    }

    let json: Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("Erro ao ler JSON do yt-dlp: {}", e))?;

    if let Some(entries) = json.get("entries").and_then(|e| e.as_array()) {
        let playlist_title = json
            .get("title")
            .and_then(|t| t.as_str())
            .unwrap_or("Playlist YouTube")
            .to_string();

        let mut tracks = Vec::new();
        for entry in entries {
            if let Some(track) = entry_to_track(entry, tracks.len() + 1) {
                tracks.push(track);
            }
        }
        if tracks.is_empty() {
            return Err("Nenhuma música encontrada na playlist.".into());
        }
        return Ok(PlaylistResult {
            playlist_title,
            is_single_video: false,
            tracks,
        });
    }

    // Vídeo único (sem array `entries`)
    if let Some(track) = entry_to_track(&json, 1) {
        return Ok(PlaylistResult {
            playlist_title: track.title.clone(),
            is_single_video: true,
            tracks: vec![track],
        });
    }

    Err("Nenhuma faixa retornada pelo yt-dlp.".into())
}
