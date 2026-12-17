use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use reqwest::blocking::Client;
use serde_json::Value;

use crate::youtube::{PlaylistResult, PlaylistTrack};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone)]
pub struct YtDlpStatus {
    pub installed: bool,
    pub version: Option<String>,
    pub path: PathBuf,
}

pub fn ytdlp_binary_path() -> PathBuf {
    let base = dirs::data_local_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("OrganizadorMP3");
    #[cfg(target_os = "windows")]
    let name = "yt-dlp.exe";
    #[cfg(not(target_os = "windows"))]
    let name = "yt-dlp";
    dir.join(name)
}

fn hidden_command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub fn get_status() -> YtDlpStatus {
    let path = ytdlp_binary_path();
    if !path.is_file() {
        return YtDlpStatus {
            installed: false,
            version: None,
            path,
        };
    }
    let version = read_version(&path);
    YtDlpStatus {
        installed: true,
        version,
        path,
    }
}

fn read_version(path: &Path) -> Option<String> {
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

/// Garante que o yt-dlp esteja instalado e atualizado.
/// Se `force` for false, só atualiza se não existir ou se tiver mais de 24h desde a última verificação.
pub fn ensure_or_update(force: bool) -> Result<YtDlpStatus, String> {
    let path = ytdlp_binary_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Erro ao criar pasta de dados: {}", e))?;
    }

    if path.is_file() {
        if !force && !needs_periodic_check(&path) {
            return Ok(get_status());
        }
        // Tenta auto-atualização rápida via `yt-dlp -U`
        if let Ok(out) = hidden_command(&path).arg("-U").output() {
            if out.status.success() {
                return Ok(get_status());
            }
        }
        if !force {
            // Se já existe e falhou a checagem periódica (ex: sem internet momentânea), ainda retorna o status atual
            return Ok(get_status());
        }
    }

    download_latest(&path)?;
    Ok(get_status())
}

fn download_latest(dest: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let url = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
    #[cfg(target_os = "linux")]
    let url = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux";
    #[cfg(target_os = "macos")]
    let url = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos";

    let client = Client::builder()
        .user_agent("OrganizadorMP3/1.0")
        .timeout(Duration::from_secs(90))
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
        let perms = fs::Permissions::from_mode(0o755);
        let _ = fs::set_permissions(&tmp_path, perms);
    }

    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
    fs::rename(&tmp_path, dest)
        .map_err(|e| format!("Erro ao instalar yt-dlp: {}", e))?;

    Ok(())
}

pub fn fetch_playlist_via_ytdlp(url: &str) -> Result<PlaylistResult, String> {
    let status = ensure_or_update(false)?;
    if !status.installed {
        return Err("yt-dlp não está disponível.".into());
    }

    match run_ytdlp_json(&status.path, url) {
        Ok(res) => Ok(res),
        Err(first_err) => {
            // Auto-cura: força atualização do yt-dlp e tenta novamente
            let _ = ensure_or_update(true);
            run_ytdlp_json(&status.path, url).map_err(|second_err| {
                format!(
                    "Falha no yt-dlp mesmo após auto-atualização.\n1ª tentativa: {}\n2ª tentativa: {}",
                    first_err, second_err
                )
            })
        }
    }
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

    let playlist_title = json
        .get("title")
        .and_then(|t| t.as_str())
        .unwrap_or("Playlist YouTube")
        .to_string();

    let entries = json
        .get("entries")
        .and_then(|e| e.as_array())
        .ok_or_else(|| "Nenhuma faixa retornada pelo yt-dlp.".to_string())?;

    let mut tracks = Vec::new();
    for entry in entries {
        let title = entry
            .get("title")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if title.is_empty() || title == "[Private video]" || title == "[Deleted video]" {
            continue;
        }
        let artist = entry
            .get("uploader")
            .or_else(|| entry.get("channel"))
            .and_then(|a| a.as_str())
            .unwrap_or("")
            .trim()
            .strip_suffix(" - Topic")
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| {
                entry
                    .get("uploader")
                    .or_else(|| entry.get("channel"))
                    .and_then(|a| a.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string()
            });

        tracks.push(PlaylistTrack {
            index: tracks.len() + 1,
            title,
            artist,
        });
    }

    if tracks.is_empty() {
        return Err("Nenhuma música encontrada na playlist.".into());
    }

    Ok(PlaylistResult {
        playlist_title,
        tracks,
    })
}
