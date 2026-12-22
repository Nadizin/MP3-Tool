use std::fs::{self, FileTimes};
use std::io::{BufRead, BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::SystemTime;

use chrono::{Duration, Local};
use id3::frame::{Picture, PictureType};
use id3::{Tag, TagLike, Version};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView};
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

use crate::matcher::{clean_artist_name, clean_display_title, sanitize_filename, split_artist_title};
use crate::youtube::PlaylistTrack;
use crate::ytdlp;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioQuality {
    Kbps320,
    Kbps256,
    Kbps192,
    Kbps128,
}

impl AudioQuality {
    pub fn label(self) -> &'static str {
        match self {
            AudioQuality::Kbps320 => "320 kbps (Máxima)",
            AudioQuality::Kbps256 => "256 kbps (Alta)",
            AudioQuality::Kbps192 => "192 kbps (Balanceada)",
            AudioQuality::Kbps128 => "128 kbps (Compacta)",
        }
    }

    pub fn ytdlp_arg(self) -> &'static str {
        match self {
            AudioQuality::Kbps320 => "320K",
            AudioQuality::Kbps256 => "256K",
            AudioQuality::Kbps192 => "192K",
            AudioQuality::Kbps128 => "128K",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilenamePattern {
    ArtistTitle,
    TitleOnly,
    NumberArtistTitle,
}

impl FilenamePattern {
    pub fn label(self) -> &'static str {
        match self {
            FilenamePattern::ArtistTitle => "Artista - Título",
            FilenamePattern::TitleOnly => "Apenas Título",
            FilenamePattern::NumberArtistTitle => "01 - Artista - Título",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DownloadOptions {
    pub dest_folder: PathBuf,
    pub quality: AudioQuality,
    pub filename_pattern: FilenamePattern,
    pub crop_cover_square: bool,
    pub clean_titles_and_tags: bool,
    pub auto_organize_dates: bool,
    pub skip_existing: bool,
    pub album_override: Option<String>,
    pub total_playlist_tracks: usize,
}

#[derive(Debug, Clone)]
pub enum TrackDownloadState {
    Queued,
    Downloading(f32),
    Converting,
    Tagging,
    Done(PathBuf),
    Skipped(String),
    Failed(String),
}

#[derive(Debug, Clone)]
pub enum DownloadEvent {
    EngineStatus { message: String, progress: f32 },
    TrackState { track_idx: usize, state: TrackDownloadState },
    Finished { done: usize, skipped: usize, failed: usize, cancelled: bool },
    FatalError(String),
}

fn re_percent() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[download\]\s+(\d+(?:\.\d+)?)%").unwrap())
}

/// Remove barras pretas simétricas (letterbox/pillarbox) de forma conservadora
/// e recorta exatamente para 1:1 (quadrado), redimensionando até 800x800 JPEG.
pub fn crop_cover_to_square(image_bytes: &[u8]) -> Result<Vec<u8>, String> {
    let img = image::load_from_memory(image_bytes)
        .map_err(|e| format!("Erro ao decodificar imagem de capa: {}", e))?;
    let cropped = crop_dynamic_image_to_square(&img);
    encode_jpeg_90(&cropped)
}

pub fn crop_dynamic_image_to_square(img: &DynamicImage) -> DynamicImage {
    let (mut w, mut h) = img.dimensions();
    if w == 0 || h == 0 {
        return img.clone();
    }

    let ratio = w as f32 / h as f32;
    let mut x0 = 0u32;
    let mut y0 = 0u32;
    let mut x1 = w;
    let mut y1 = h;

    // Se não for quase quadrada, detecta barras pretas de letterbox/pillarbox
    if ratio > 1.15 || ratio < 0.87 {
        let rgb = img.to_rgb8();
        let max_trim_x = (w as f32 * 0.22) as u32;
        let max_trim_y = (h as f32 * 0.22) as u32;
        const DARK_THRESHOLD: f32 = 14.0;

        if ratio > 1.15 {
            // Tenta remover barras laterais (pillarbox)
            let mut left = 0u32;
            while left < max_trim_x && is_column_dark(&rgb, left, h, DARK_THRESHOLD) {
                left += 1;
            }
            let mut right = 0u32;
            while right < max_trim_x && is_column_dark(&rgb, w - 1 - right, h, DARK_THRESHOLD) {
                right += 1;
            }
            if left > 2 && right > 2 && (left as i32 - right as i32).unsigned_abs() < w / 10 {
                x0 = left;
                x1 = w - right;
            }
        } else {
            // Tenta remover barras horizontais (letterbox)
            let mut top = 0u32;
            while top < max_trim_y && is_row_dark(&rgb, top, w, DARK_THRESHOLD) {
                top += 1;
            }
            let mut bottom = 0u32;
            while bottom < max_trim_y && is_row_dark(&rgb, h - 1 - bottom, w, DARK_THRESHOLD) {
                bottom += 1;
            }
            if top > 2 && bottom > 2 && (top as i32 - bottom as i32).unsigned_abs() < h / 10 {
                y0 = top;
                y1 = h - bottom;
            }
        }
    }

    w = x1.saturating_sub(x0).max(1);
    h = y1.saturating_sub(y0).max(1);

    // Center-crop exato 1:1
    let side = w.min(h);
    let cx = x0 + (w - side) / 2;
    let cy = y0 + (h - side) / 2;

    let sq = img.crop_imm(cx, cy, side, side);
    if side > 800 {
        sq.resize_exact(800, 800, FilterType::Lanczos3)
    } else {
        sq
    }
}

fn is_column_dark(rgb: &image::RgbImage, x: u32, h: u32, threshold: f32) -> bool {
    let step = (h / 48).max(1);
    let mut sum = 0.0f32;
    let mut count = 0u32;
    let mut y = 0;
    while y < h {
        let p = rgb.get_pixel(x, y);
        sum += 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
        count += 1;
        y += step;
    }
    count > 0 && (sum / count as f32) < threshold
}

fn is_row_dark(rgb: &image::RgbImage, y: u32, w: u32, threshold: f32) -> bool {
    let step = (w / 48).max(1);
    let mut sum = 0.0f32;
    let mut count = 0u32;
    let mut x = 0;
    while x < w {
        let p = rgb.get_pixel(x, y);
        sum += 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
        count += 1;
        x += step;
    }
    count > 0 && (sum / count as f32) < threshold
}

pub fn encode_jpeg_90(img: &DynamicImage) -> Result<Vec<u8>, String> {
    let rgb = img.to_rgb8();
    let mut buf = Cursor::new(Vec::new());
    let mut encoder = JpegEncoder::new_with_quality(&mut buf, 90);
    encoder
        .encode(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|e| format!("Erro ao codificar JPEG da capa: {}", e))?;
    Ok(buf.into_inner())
}

pub struct TrackMeta {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub year: Option<i32>,
    pub track_number: Option<u32>,
    pub total_tracks: Option<u32>,
}

/// Grava metadados e capa em ID3v2.3 (máxima compatibilidade com Windows Explorer, Android e carros).
pub fn write_id3v23_tags(
    mp3_path: &Path,
    meta: &TrackMeta,
    cover_jpeg: Option<&[u8]>,
) -> Result<(), String> {
    let mut tag = Tag::read_from_path(mp3_path).unwrap_or_else(|_| Tag::with_version(Version::Id3v23));

    if !meta.title.is_empty() {
        tag.set_title(&meta.title);
    }
    if !meta.artist.is_empty() {
        tag.set_artist(&meta.artist);
    }
    if !meta.album.is_empty() {
        tag.set_album(&meta.album);
    }
    if let Some(y) = meta.year {
        tag.set_year(y);
    }
    if let Some(num) = meta.track_number {
        tag.set_track(num);
    }
    if let Some(total) = meta.total_tracks {
        tag.set_total_tracks(total);
    }

    if let Some(bytes) = cover_jpeg {
        tag.remove_all_pictures();
        tag.add_frame(Picture {
            mime_type: "image/jpeg".to_string(),
            picture_type: PictureType::CoverFront,
            description: "Cover".to_string(),
            data: bytes.to_vec(),
        });
    }

    tag.write_to_path(mp3_path, Version::Id3v23)
        .map_err(|e| format!("Erro ao gravar tags ID3v2.3: {}", e))
}

fn build_metadata(
    track: &PlaylistTrack,
    info_json: Option<&Value>,
    clean: bool,
    album_override: Option<&str>,
    total_tracks: usize,
) -> TrackMeta {
    let mut title = info_json
        .and_then(|j| j.get("track").and_then(|v| v.as_str()))
        .filter(|s| !s.trim().is_empty())
        .or_else(|| info_json.and_then(|j| j.get("title").and_then(|v| v.as_str())))
        .unwrap_or(&track.title)
        .trim()
        .to_string();

    let mut artist = info_json
        .and_then(|j| j.get("artist").and_then(|v| v.as_str()))
        .filter(|s| !s.trim().is_empty())
        .or_else(|| info_json.and_then(|j| j.get("creator").and_then(|v| v.as_str())))
        .or_else(|| info_json.and_then(|j| j.get("uploader").and_then(|v| v.as_str())))
        .or_else(|| info_json.and_then(|j| j.get("channel").and_then(|v| v.as_str())))
        .unwrap_or(&track.artist)
        .trim()
        .to_string();

    let raw_album = album_override
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .or_else(|| {
            info_json
                .and_then(|j| j.get("album").and_then(|v| v.as_str()))
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_string())
        })
        .unwrap_or_default();

    let year = info_json
        .and_then(|j| {
            j.get("release_year")
                .and_then(|v| v.as_i64())
                .or_else(|| {
                    j.get("release_date")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.get(0..4))
                        .and_then(|s| s.parse::<i64>().ok())
                })
                .or_else(|| {
                    j.get("upload_date")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.get(0..4))
                        .and_then(|s| s.parse::<i64>().ok())
                })
        })
        .map(|y| y as i32);

    if clean {
        title = clean_display_title(&title);
        artist = clean_artist_name(&artist);
        // Se título vier no formato "Artista - Música" e não tiver campo `track` dedicado do YT Music
        let has_dedicated_track = info_json
            .and_then(|j| j.get("track").and_then(|v| v.as_str()))
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        if !has_dedicated_track {
            if let Some((a, t)) = split_artist_title(&title) {
                artist = clean_artist_name(&a);
                title = clean_display_title(&t);
            }
        }
    }

    TrackMeta {
        title,
        artist,
        album: raw_album,
        year,
        track_number: Some(track.index as u32),
        total_tracks: if total_tracks > 0 {
            Some(total_tracks as u32)
        } else {
            None
        },
    }
}

fn format_output_filename(meta: &TrackMeta, pattern: FilenamePattern, index: usize) -> String {
    let base = match pattern {
        FilenamePattern::ArtistTitle => {
            if !meta.artist.is_empty() && !meta.title.is_empty() {
                format!("{} - {}", meta.artist, meta.title)
            } else {
                meta.title.clone()
            }
        }
        FilenamePattern::TitleOnly => meta.title.clone(),
        FilenamePattern::NumberArtistTitle => {
            if !meta.artist.is_empty() && !meta.title.is_empty() {
                format!("{:02} - {} - {}", index, meta.artist, meta.title)
            } else {
                format!("{:02} - {}", index, meta.title)
            }
        }
    };
    format!("{}.mp3", sanitize_filename(&base))
}

fn unique_dest_path(dest_folder: &Path, file_name: &str) -> PathBuf {
    let candidate = dest_folder.join(file_name);
    if !candidate.exists() {
        return candidate;
    }
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("musica");
    for n in 2..=999 {
        let p = dest_folder.join(format!("{} ({}).mp3", stem, n));
        if !p.exists() {
            return p;
        }
    }
    candidate
}

/// Executa a fila de download faixa a faixa em background thread.
pub fn run_download_queue(
    tracks: Vec<PlaylistTrack>,
    options: DownloadOptions,
    tx: Sender<DownloadEvent>,
    cancel: Arc<AtomicBool>,
) {
    if let Err(e) = fs::create_dir_all(&options.dest_folder) {
        let _ = tx.send(DownloadEvent::FatalError(format!(
            "Não foi possível criar a pasta destino: {}",
            e
        )));
        return;
    }

    // 1. Garantir yt-dlp
    let _ = tx.send(DownloadEvent::EngineStatus {
        message: "Verificando yt-dlp...".into(),
        progress: 0.05,
    });
    let ytdlp_status = match ytdlp::ensure_or_update_ytdlp(false) {
        Ok(s) if s.ytdlp_installed => s,
        Ok(_) => {
            let _ = tx.send(DownloadEvent::FatalError("yt-dlp não está disponível.".into()));
            return;
        }
        Err(e) => {
            let _ = tx.send(DownloadEvent::FatalError(format!(
                "Erro ao preparar yt-dlp: {}",
                e
            )));
            return;
        }
    };

    // 2. Garantir ffmpeg (auto-download na primeira vez!)
    let ffmpeg_path = match ytdlp::ensure_ffmpeg(|prog, msg| {
        let _ = tx.send(DownloadEvent::EngineStatus {
            message: msg.to_string(),
            progress: prog,
        });
    }) {
        Ok(p) => p,
        Err(e) => {
            let _ = tx.send(DownloadEvent::FatalError(format!(
                "Erro ao preparar FFmpeg: {}",
                e
            )));
            return;
        }
    };

    let _ = tx.send(DownloadEvent::EngineStatus {
        message: "Motores prontos".into(),
        progress: 1.0,
    });

    let tmp_root = options.dest_folder.join(".mp3tool_tmp");
    let _ = fs::create_dir_all(&tmp_root);

    let mut done_count = 0usize;
    let mut skipped_count = 0usize;
    let mut failed_count = 0usize;
    let mut cancelled = false;
    let mut completed_paths: Vec<(usize, PathBuf)> = Vec::new();

    for (pos, track) in tracks.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }

        let target_url = if !track.url.is_empty() {
            track.url.clone()
        } else if !track.video_id.is_empty() {
            format!("https://www.youtube.com/watch?v={}", track.video_id)
        } else {
            failed_count += 1;
            let _ = tx.send(DownloadEvent::TrackState {
                track_idx: pos,
                state: TrackDownloadState::Failed("URL da faixa ausente".into()),
            });
            continue;
        };

        // Cria pasta temporária isolada por faixa
        let item_dir = tmp_root.join(format!("item_{}_{}", pos, track.index));
        let _ = fs::remove_dir_all(&item_dir);
        if let Err(e) = fs::create_dir_all(&item_dir) {
            failed_count += 1;
            let _ = tx.send(DownloadEvent::TrackState {
                track_idx: pos,
                state: TrackDownloadState::Failed(format!("Erro temp: {}", e)),
            });
            continue;
        }

        let _ = tx.send(DownloadEvent::TrackState {
            track_idx: pos,
            state: TrackDownloadState::Downloading(0.0),
        });

        let mut cmd = ytdlp::hidden_command(&ytdlp_status.ytdlp_path);
        let out_tmpl = item_dir.join("track.%(ext)s");
        cmd.args([
            "--no-playlist",
            "--no-warnings",
            "--newline",
            "--progress",
            "-x",
            "--audio-format",
            "mp3",
            "--audio-quality",
            options.quality.ytdlp_arg(),
            "--write-thumbnail",
            "--convert-thumbnails",
            "jpg",
            "--write-info-json",
            "-o",
            &out_tmpl.to_string_lossy(),
        ]);

        if let Some(ffmpeg_dir) = ffmpeg_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            cmd.args(["--ffmpeg-location", &ffmpeg_dir.to_string_lossy()]);
        }

        cmd.arg(&target_url)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = fs::remove_dir_all(&item_dir);
                failed_count += 1;
                let _ = tx.send(DownloadEvent::TrackState {
                    track_idx: pos,
                    state: TrackDownloadState::Failed(format!("Erro ao iniciar yt-dlp: {}", e)),
                });
                continue;
            }
        };

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let stderr_handle = std::thread::spawn(move || {
            let mut buf = String::new();
            if let Some(se) = stderr {
                let reader = BufReader::new(se);
                for line in reader.lines().map_while(Result::ok) {
                    if !buf.is_empty() {
                        buf.push('\n');
                    }
                    buf.push_str(&line);
                }
            }
            buf
        });

        if let Some(so) = stdout {
            let reader = BufReader::new(so);
            for line in reader.lines().map_while(Result::ok) {
                if cancel.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    break;
                }
                if let Some(cap) = re_percent().captures(&line) {
                    if let Ok(pct) = cap[1].parse::<f32>() {
                        let _ = tx.send(DownloadEvent::TrackState {
                            track_idx: pos,
                            state: TrackDownloadState::Downloading((pct / 100.0).clamp(0.0, 1.0)),
                        });
                    }
                } else if line.contains("[ExtractAudio]") || line.contains("[ThumbnailsConvertor]")
                {
                    let _ = tx.send(DownloadEvent::TrackState {
                        track_idx: pos,
                        state: TrackDownloadState::Converting,
                    });
                }
            }
        }

        let status = child.wait();
        let stderr_text = stderr_handle.join().unwrap_or_default();

        if cancel.load(Ordering::Relaxed) {
            let _ = fs::remove_dir_all(&item_dir);
            cancelled = true;
            break;
        }

        let ok = status.map(|s| s.success()).unwrap_or(false);
        if !ok {
            let _ = fs::remove_dir_all(&item_dir);
            failed_count += 1;
            let short_err = stderr_text
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("Falha no download")
                .to_string();
            let _ = tx.send(DownloadEvent::TrackState {
                track_idx: pos,
                state: TrackDownloadState::Failed(short_err),
            });
            continue;
        }

        // Localiza arquivos gerados (.mp3, .info.json, thumbnail)
        let mp3_tmp = item_dir.join("track.mp3");
        if !mp3_tmp.is_file() {
            let _ = fs::remove_dir_all(&item_dir);
            failed_count += 1;
            let _ = tx.send(DownloadEvent::TrackState {
                track_idx: pos,
                state: TrackDownloadState::Failed("Arquivo MP3 não foi gerado".into()),
            });
            continue;
        }

        let _ = tx.send(DownloadEvent::TrackState {
            track_idx: pos,
            state: TrackDownloadState::Tagging,
        });

        let info_json: Option<Value> = fs::read_to_string(item_dir.join("track.info.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok());

        let meta = build_metadata(
            track,
            info_json.as_ref(),
            options.clean_titles_and_tags,
            options.album_override.as_deref(),
            options.total_playlist_tracks,
        );

        let desired_name = format_output_filename(&meta, options.filename_pattern, track.index);
        let direct_dest = options.dest_folder.join(&desired_name);
        if options.skip_existing && direct_dest.exists() {
            let _ = fs::remove_dir_all(&item_dir);
            skipped_count += 1;
            let _ = tx.send(DownloadEvent::TrackState {
                track_idx: pos,
                state: TrackDownloadState::Skipped("Já existe".into()),
            });
            continue;
        }

        // Carrega thumbnail e recorta 1:1 se ativado
        let thumb_bytes = find_thumb_file(&item_dir).and_then(|p| fs::read(p).ok());
        let cover_jpeg = match thumb_bytes {
            Some(bytes) if options.crop_cover_square => crop_cover_to_square(&bytes).ok().or(Some(bytes)),
            Some(bytes) => Some(bytes),
            None => None,
        };

        let _ = write_id3v23_tags(&mp3_tmp, &meta, cover_jpeg.as_deref());

        let final_path = if options.skip_existing {
            direct_dest
        } else {
            unique_dest_path(&options.dest_folder, &desired_name)
        };

        let move_res = fs::rename(&mp3_tmp, &final_path)
            .or_else(|_| fs::copy(&mp3_tmp, &final_path).map(|_| ()));

        let _ = fs::remove_dir_all(&item_dir);

        match move_res {
            Ok(()) => {
                done_count += 1;
                completed_paths.push((track.index, final_path.clone()));
                let _ = tx.send(DownloadEvent::TrackState {
                    track_idx: pos,
                    state: TrackDownloadState::Done(final_path),
                });
            }
            Err(e) => {
                failed_count += 1;
                let _ = tx.send(DownloadEvent::TrackState {
                    track_idx: pos,
                    state: TrackDownloadState::Failed(format!("Erro ao mover MP3: {}", e)),
                });
            }
        }
    }

    let _ = fs::remove_dir_all(&tmp_root);

    // Organiza datas de modificação automaticamente na ordem da playlist se solicitado
    if options.auto_organize_dates && !completed_paths.is_empty() {
        let now = Local::now();
        for (playlist_idx, path) in &completed_paths {
            let offset = playlist_idx.saturating_sub(1) as i64;
            let dt = now - Duration::days(offset);
            let sys: SystemTime = dt.into();
            let times = FileTimes::new().set_accessed(sys).set_modified(sys);
            if let Ok(f) = fs::OpenOptions::new().write(true).open(path) {
                let _ = f.set_times(times);
            }
        }
    }

    let _ = tx.send(DownloadEvent::Finished {
        done: done_count,
        skipped: skipped_count,
        failed: failed_count,
        cancelled,
    });
}

fn find_thumb_file(dir: &Path) -> Option<PathBuf> {
    let preferred = ["track.jpg", "track.jpeg", "track.png", "track.webp"];
    for name in preferred {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            matches!(
                p.extension().and_then(|e| e.to_str()).map(|s| s.to_lowercase()).as_deref(),
                Some("jpg") | Some("jpeg") | Some("png") | Some("webp")
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    #[test]
    fn test_crop_cover_16_9_with_black_bars() {
        // Cria imagem 320x180 com barras pretas laterais (40px cada lado) e miolo colorido 240x180
        let mut img = RgbImage::from_pixel(320, 180, Rgb([0, 0, 0]));
        for y in 0..180 {
            for x in 40..280 {
                img.put_pixel(x, y, Rgb([200, 80, 50]));
            }
        }
        let dyn_img = DynamicImage::ImageRgb8(img);
        let cropped = crop_dynamic_image_to_square(&dyn_img);
        let (w, h) = cropped.dimensions();
        assert_eq!(w, h, "Capa deve ser exatamente 1:1");
        assert_eq!(w, 180, "Deve remover as barras pretas e centralizar em 180x180");
        let center = cropped.get_pixel(90, 90);
        assert!(center[0] > 180, "Centro deve preservar a arte");
    }

    #[test]
    fn test_crop_cover_dark_image_safe() {
        // Imagem escura inteira 400x200 não deve colapsar
        let img = RgbImage::from_pixel(400, 200, Rgb([5, 5, 5]));
        let dyn_img = DynamicImage::ImageRgb8(img);
        let cropped = crop_dynamic_image_to_square(&dyn_img);
        let (w, h) = cropped.dimensions();
        assert_eq!(w, h);
        assert!(w >= 180, "Não deve destruir capas naturalmente escuras");
    }
}
