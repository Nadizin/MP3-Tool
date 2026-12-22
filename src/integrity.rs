use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

use id3::{Tag, TagLike};
use rayon::prelude::*;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::matcher::{normalize_basic, AUDIO_EXTENSIONS};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanMode {
    Fast,
    Deep,
}

impl ScanMode {
    pub fn label(self) -> &'static str {
        match self {
            ScanMode::Fast => "Rápido (Cabeçalho + início)",
            ScanMode::Deep => "Profundo (Decodifica tudo)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthStatus {
    Ok,
    Warning,
    Corrupted,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct FileHealthEntry {
    pub path: PathBuf,
    pub file_name: String,
    pub size_bytes: u64,
    pub duration_secs: Option<u64>,
    pub bitrate_kbps: Option<u32>,
    pub has_cover: bool,
    pub cover_is_square: bool,
    pub has_basic_tags: bool,
    pub status: HealthStatus,
    pub issues: Vec<String>,
    pub is_duplicate: bool,
    pub selected: bool,
}

#[derive(Debug, Clone)]
pub struct AudioHealthReport {
    pub folder: PathBuf,
    pub total: usize,
    pub ok_count: usize,
    pub warning_count: usize,
    pub corrupted_count: usize,
    pub duplicate_count: usize,
    pub entries: Vec<FileHealthEntry>,
}

#[derive(Debug, Clone)]
pub enum HealthEvent {
    Progress { done: usize, total: usize },
    Done(AudioHealthReport),
    Error(String),
}

fn collect_audio_files(folder: &Path, recursive: bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if recursive {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if name != "_Corrompidos" && name != ".mp3tool_tmp" {
                    collect_audio_files(&path, true, out);
                }
            }
        } else if path.is_file() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_lowercase())
                .unwrap_or_default();
            if AUDIO_EXTENSIONS.contains(&ext.as_str()) {
                out.push(path);
            }
        }
    }
}

fn quick_hash_file(path: &Path, size: u64) -> Option<u64> {
    let mut f = File::open(path).ok()?;
    let mut buf = vec![0u8; 4096.min(size as usize)];
    let n = f.read(&mut buf).ok()?;
    // FNV-1a 64-bit simples e muito rápido
    let mut h: u64 = 0xcbf29ce484222325;
    for b in &buf[..n] {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    Some(h)
}

fn check_single_file(path: &Path, mode: ScanMode) -> FileHealthEntry {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    let size_bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let mut issues = Vec::new();
    let mut corrupted = false;

    if size_bytes == 0 {
        return FileHealthEntry {
            path: path.to_path_buf(),
            file_name,
            size_bytes: 0,
            duration_secs: None,
            bitrate_kbps: None,
            has_cover: false,
            cover_is_square: false,
            has_basic_tags: false,
            status: HealthStatus::Corrupted,
            issues: vec!["Arquivo vazio (0 bytes)".into()],
            is_duplicate: false,
            selected: true,
        };
    }

    if size_bytes < 2048 {
        issues.push("Arquivo muito pequeno (< 2 KB)".into());
        corrupted = true;
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    // Inspeciona tags ID3 e capa (principalmente MP3)
    let mut has_cover = false;
    let mut cover_is_square = false;
    let mut has_basic_tags = false;

    if ext == "mp3" {
        if let Ok(tag) = Tag::read_from_path(path) {
            let has_title = tag.title().map(|s| !s.trim().is_empty()).unwrap_or(false);
            let has_artist = tag.artist().map(|s| !s.trim().is_empty()).unwrap_or(false);
            has_basic_tags = has_title && has_artist;
            if let Some(pic) = tag.pictures().next() {
                has_cover = true;
                if let Ok(img) = ::image::load_from_memory(&pic.data) {
                    let (w, h) = (img.width(), img.height());
                    if w > 0 && h > 0 {
                        let ratio = w as f32 / h as f32;
                        cover_is_square = (0.90..=1.12).contains(&ratio);
                    }
                }
            }
        }
        if !has_basic_tags {
            issues.push("Sem tags básicas (título/artista)".into());
        }
        if !has_cover {
            issues.push("Sem capa embutida".into());
        } else if !cover_is_square {
            issues.push("Capa não é quadrada (1:1)".into());
        }
    } else {
        has_basic_tags = true;
        has_cover = true;
        cover_is_square = true;
    }

    // Verificação de integridade de áudio via Symphonia
    let mut duration_secs = None;
    let mut bitrate_kbps = None;

    match File::open(path) {
        Err(e) => {
            issues.push(format!("Não foi possível abrir: {}", e));
            corrupted = true;
        }
        Ok(file) => {
            let mss = MediaSourceStream::new(Box::new(file), Default::default());
            let mut hint = Hint::new();
            if !ext.is_empty() {
                hint.with_extension(&ext);
            }

            match symphonia::default::get_probe().format(
                &hint,
                mss,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            ) {
                Err(e) => {
                    issues.push(format!("Cabeçalho inválido: {}", e));
                    corrupted = true;
                }
                Ok(probed) => {
                    let mut format = probed.format;
                    let maybe_track = format
                        .tracks()
                        .iter()
                        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
                        .cloned();

                    match maybe_track {
                        None => {
                            issues.push("Nenhuma faixa de áudio encontrada".into());
                            corrupted = true;
                        }
                        Some(track) => {
                            if let (Some(n_frames), Some(tb)) =
                                (track.codec_params.n_frames, track.codec_params.time_base)
                            {
                                let t = tb.calc_time(n_frames);
                                if t.seconds > 0 {
                                    duration_secs = Some(t.seconds);
                                    let kbps = ((size_bytes as f64 * 8.0) / t.seconds as f64 / 1000.0)
                                        .round() as u32;
                                    bitrate_kbps = Some(kbps);
                                    if kbps < 96 && kbps > 0 {
                                        issues.push(format!("Bitrate baixo (~{} kbps)", kbps));
                                    }
                                }
                            }

                            match symphonia::default::get_codecs()
                                .make(&track.codec_params, &DecoderOptions::default())
                            {
                                Err(e) => {
                                    issues.push(format!("Codec não suportado/inválido: {}", e));
                                    corrupted = true;
                                }
                                Ok(mut decoder) => {
                                    let track_id = track.id;
                                    let max_packets = match mode {
                                        ScanMode::Fast => 18usize,
                                        ScanMode::Deep => usize::MAX,
                                    };
                                    let mut valid_packets = 0usize;
                                    let mut decode_errors = 0usize;
                                    let mut fatal_error = false;

                                    while valid_packets + decode_errors < max_packets {
                                        let packet = match format.next_packet() {
                                            Ok(p) => p,
                                            Err(SymphError::IoError(err))
                                                if err.kind()
                                                    == std::io::ErrorKind::UnexpectedEof =>
                                            {
                                                break;
                                            }
                                            Err(SymphError::ResetRequired) => {
                                                decoder.reset();
                                                continue;
                                            }
                                            Err(SymphError::DecodeError(_)) => {
                                                decode_errors += 1;
                                                if decode_errors >= 3 {
                                                    fatal_error = true;
                                                    break;
                                                }
                                                continue;
                                            }
                                            Err(_) => {
                                                fatal_error = true;
                                                break;
                                            }
                                        };

                                        if packet.track_id() != track_id {
                                            continue;
                                        }

                                        match decoder.decode(&packet) {
                                            Ok(_) => valid_packets += 1,
                                            Err(SymphError::DecodeError(_)) => {
                                                decode_errors += 1;
                                                if decode_errors >= 3 {
                                                    fatal_error = true;
                                                    break;
                                                }
                                            }
                                            Err(SymphError::ResetRequired) => {
                                                decoder.reset();
                                            }
                                            Err(_) => {
                                                decode_errors += 1;
                                                if decode_errors >= 3 {
                                                    fatal_error = true;
                                                    break;
                                                }
                                            }
                                        }
                                    }

                                    if valid_packets == 0 {
                                        issues.push("Nenhum frame de áudio válido".into());
                                        corrupted = true;
                                    } else if fatal_error || decode_errors >= 3 {
                                        issues.push(format!(
                                            "Fluxo corrompido ({} erros de frame)",
                                            decode_errors
                                        ));
                                        corrupted = true;
                                    } else if decode_errors > 0 {
                                        issues.push(format!(
                                            "{} aviso(s) leve(s) de decodificação",
                                            decode_errors
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let status = if corrupted {
        HealthStatus::Corrupted
    } else if !issues.is_empty() {
        HealthStatus::Warning
    } else {
        HealthStatus::Ok
    };

    FileHealthEntry {
        path: path.to_path_buf(),
        file_name,
        size_bytes,
        duration_secs,
        bitrate_kbps,
        has_cover,
        cover_is_square,
        has_basic_tags,
        status,
        issues,
        is_duplicate: false,
        selected: corrupted,
    }
}

/// Escaneia uma pasta em paralelo usando `rayon` e envia progresso/relatório pelo canal.
pub fn scan_folder_health(
    folder: PathBuf,
    mode: ScanMode,
    recursive: bool,
    tx: Sender<HealthEvent>,
    cancel: Arc<AtomicBool>,
) {
    if !folder.is_dir() {
        let _ = tx.send(HealthEvent::Error("A pasta selecionada não existe.".into()));
        return;
    }

    let mut files = Vec::new();
    collect_audio_files(&folder, recursive, &mut files);
    files.sort();

    let total = files.len();
    let _ = tx.send(HealthEvent::Progress { done: 0, total });

    if total == 0 {
        let _ = tx.send(HealthEvent::Done(AudioHealthReport {
            folder,
            total: 0,
            ok_count: 0,
            warning_count: 0,
            corrupted_count: 0,
            duplicate_count: 0,
            entries: Vec::new(),
        }));
        return;
    }

    let done_counter = AtomicUsize::new(0);
    let tx_clone = tx.clone();
    let cancel_clone = cancel.clone();

    let mut entries: Vec<FileHealthEntry> = files
        .par_iter()
        .filter_map(|p| {
            if cancel_clone.load(Ordering::Relaxed) {
                return None;
            }
            let entry = check_single_file(p, mode);
            let done = done_counter.fetch_add(1, Ordering::Relaxed) + 1;
            if done == total || done % 5 == 0 {
                let _ = tx_clone.send(HealthEvent::Progress { done, total });
            }
            Some(entry)
        })
        .collect();

    // Detecta duplicados (por hash rápido + tamanho OU nome normalizado idêntico)
    let mut seen_hash: HashMap<(u64, u64), usize> = HashMap::new();
    let mut seen_norm: HashMap<String, usize> = HashMap::new();
    let mut dup_indices = HashSet::new();

    for (i, e) in entries.iter().enumerate() {
        if e.size_bytes > 0 {
            if let Some(h) = quick_hash_file(&e.path, e.size_bytes) {
                if let Some(&prev) = seen_hash.get(&(e.size_bytes, h)) {
                    dup_indices.insert(prev);
                    dup_indices.insert(i);
                } else {
                    seen_hash.insert((e.size_bytes, h), i);
                }
            }
        }
        let stem = e
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&e.file_name);
        let norm = normalize_basic(stem);
        if norm.len() >= 4 {
            if let Some(&prev) = seen_norm.get(&norm) {
                dup_indices.insert(prev);
                dup_indices.insert(i);
            } else {
                seen_norm.insert(norm, i);
            }
        }
    }

    for i in dup_indices {
        entries[i].is_duplicate = true;
        entries[i].issues.push("Possível duplicado".into());
        if entries[i].status == HealthStatus::Ok {
            entries[i].status = HealthStatus::Warning;
        }
    }

    // Ordena: Corrompidos -> Avisos -> OK
    entries.sort_by(|a, b| {
        let rank = |s: HealthStatus| match s {
            HealthStatus::Corrupted => 0,
            HealthStatus::Warning => 1,
            HealthStatus::Ok => 2,
        };
        rank(a.status)
            .cmp(&rank(b.status))
            .then_with(|| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()))
    });

    let ok_count = entries.iter().filter(|e| e.status == HealthStatus::Ok).count();
    let warning_count = entries
        .iter()
        .filter(|e| e.status == HealthStatus::Warning)
        .count();
    let corrupted_count = entries
        .iter()
        .filter(|e| e.status == HealthStatus::Corrupted)
        .count();
    let duplicate_count = entries.iter().filter(|e| e.is_duplicate).count();

    let _ = tx.send(HealthEvent::Done(AudioHealthReport {
        folder,
        total: entries.len(),
        ok_count,
        warning_count,
        corrupted_count,
        duplicate_count,
        entries,
    }));
}

/// Move arquivos para `<base_folder>/_Corrompidos/` sem sobrescrever.
pub fn quarantine_files(paths: &[PathBuf], base_folder: &Path) -> (usize, usize) {
    let q_dir = base_folder.join("_Corrompidos");
    if fs::create_dir_all(&q_dir).is_err() {
        return (0, paths.len());
    }
    let mut moved = 0;
    let mut errors = 0;
    for p in paths {
        let Some(name) = p.file_name() else {
            errors += 1;
            continue;
        };
        let mut dest = q_dir.join(name);
        if dest.exists() {
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("audio");
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("mp3");
            for n in 2..=999 {
                let c = q_dir.join(format!("{} ({}).{}", stem, n, ext));
                if !c.exists() {
                    dest = c;
                    break;
                }
            }
        }
        let ok = fs::rename(p, &dest)
            .or_else(|_| fs::copy(p, &dest).and_then(|_| fs::remove_file(p)))
            .is_ok();
        if ok {
            moved += 1;
        } else {
            errors += 1;
        }
    }
    (moved, errors)
}

pub fn delete_files(paths: &[PathBuf]) -> (usize, usize) {
    let mut deleted = 0;
    let mut errors = 0;
    for p in paths {
        if fs::remove_file(p).is_ok() {
            deleted += 1;
        } else {
            errors += 1;
        }
    }
    (deleted, errors)
}

pub fn export_report_txt(report: &AudioHealthReport, dest: &Path) -> Result<(), String> {
    let mut out = File::create(dest).map_err(|e| format!("Erro ao criar relatório: {}", e))?;
    writeln!(out, "MP3 Tool — Relatório de Saúde de Áudio").map_err(|e| e.to_string())?;
    writeln!(out, "Pasta: {}", report.folder.display()).map_err(|e| e.to_string())?;
    writeln!(
        out,
        "Total: {} | Íntegros: {} | Avisos: {} | Corrompidos: {} | Duplicados: {}\n",
        report.total,
        report.ok_count,
        report.warning_count,
        report.corrupted_count,
        report.duplicate_count
    )
    .map_err(|e| e.to_string())?;

    for e in &report.entries {
        let tag = match e.status {
            HealthStatus::Ok => "[OK]",
            HealthStatus::Warning => "[AVISO]",
            HealthStatus::Corrupted => "[CORROMPIDO]",
        };
        let detail = if e.issues.is_empty() {
            "Sem problemas".to_string()
        } else {
            e.issues.join("; ")
        };
        writeln!(out, "{} {} — {}", tag, e.file_name, detail).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_empty_and_garbage_mp3_detected() {
        let tmp_dir = std::env::temp_dir().join("mp3tool_integrity_test");
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).unwrap();

        let empty = tmp_dir.join("empty.mp3");
        fs::write(&empty, b"").unwrap();
        let res_empty = check_single_file(&empty, ScanMode::Fast);
        assert_eq!(res_empty.status, HealthStatus::Corrupted);

        let garbage = tmp_dir.join("garbage.mp3");
        fs::write(&garbage, vec![0xDEu8; 4096]).unwrap();
        let res_garbage = check_single_file(&garbage, ScanMode::Deep);
        assert_eq!(res_garbage.status, HealthStatus::Corrupted);

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
