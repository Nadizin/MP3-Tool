use chrono::{DateTime, Duration, Local};
use deunicode::deunicode;
use regex::Regex;
use std::collections::HashSet;
use std::fs::{self, FileTimes};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;
use strsim::{jaro_winkler, normalized_levenshtein};

use crate::youtube::PlaylistTrack;

pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "m4a", "flac", "ogg", "opus", "wav", "aac", "wma",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpacingMode {
    Days,
    Hours,
    Seconds,
}

#[derive(Debug, Clone)]
pub struct LocalAudioFile {
    pub path: PathBuf,
    pub file_name: String,
    pub stem: String,
    pub norm_full: String,
    pub norm_no_track_num: String,
    pub norm_title_part: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MatchRow {
    pub playlist_index: usize, // 1-based
    pub yt_title: String,
    pub yt_artist: String,
    pub matched_file: Option<LocalAudioFile>,
    pub score: f64,
    pub planned_date: Option<DateTime<Local>>,
    pub apply_status: Option<Result<(), String>>,
}

#[derive(Debug, Clone)]
pub struct PatternSummary {
    pub yt_pattern: String,
    pub folder_pattern: String,
    pub total_yt: usize,
    pub total_files: usize,
    pub matched_count: usize,
    pub unmatched_count: usize,
}

#[derive(Debug, Clone)]
pub struct AnalysisResult {
    pub rows: Vec<MatchRow>,
    pub summary: PatternSummary,
}

fn re_yt_id() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s*[\[\(][A-Za-z0-9_-]{11}[\]\)]\s*$").unwrap())
}

fn re_track_num() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*(?:\[\d{1,3}\]|\d{1,3})\s*[-._)]\s*").unwrap())
}

fn re_noise_tags() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)[\(\[](official\s*(music\s*)?(video|audio|lyric\s*video|visualizer)|audio\s*oficial|clipe\s*oficial|video\s*oficial|lyrics?|letra|visualizer|hd|4k|hq|explicit|clean|remastered(\s*\d{4})?)[\)\]]").unwrap()
    })
}

fn re_multi_space() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s+").unwrap())
}

/// Normaliza uma string removendo acentos, tags de ruído do YouTube e pontuação.
pub fn normalize_basic(input: &str) -> String {
    let ascii = deunicode(input);
    let no_id = re_yt_id().replace_all(&ascii, " ");
    let no_noise = re_noise_tags().replace_all(&no_id, " ");
    let cleaned: String = no_noise
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c
            } else {
                ' '
            }
        })
        .collect();
    re_multi_space().replace_all(cleaned.trim(), " ").to_string()
}

pub fn strip_track_number(input: &str) -> String {
    re_track_num().replace(input, "").to_string()
}

fn split_artist_title(input: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = input.splitn(2, " - ").collect();
    if parts.len() == 2 && !parts[0].trim().is_empty() && !parts[1].trim().is_empty() {
        Some((parts[0].trim().to_string(), parts[1].trim().to_string()))
    } else {
        None
    }
}

/// Escaneia uma pasta e retorna todos os arquivos de áudio suportados.
pub fn scan_audio_folder(folder: &Path) -> Result<Vec<LocalAudioFile>, String> {
    let entries = fs::read_dir(folder)
        .map_err(|e| format!("Não foi possível abrir a pasta '{}': {}", folder.display(), e))?;

    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
            .unwrap_or_default();

        if !AUDIO_EXTENSIONS.contains(&ext.as_str()) {
            continue;
        }

        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();

        let no_num = strip_track_number(&stem);
        let norm_full = normalize_basic(&stem);
        let norm_no_track_num = normalize_basic(&no_num);
        let norm_title_part = split_artist_title(&no_num).map(|(_, t)| normalize_basic(&t));

        files.push(LocalAudioFile {
            path,
            file_name,
            stem,
            norm_full,
            norm_no_track_num,
            norm_title_part,
        });
    }

    files.sort_by(|a, b| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()));
    Ok(files)
}

fn token_jaccard(a: &str, b: &str) -> f64 {
    let set_a: HashSet<&str> = a.split_whitespace().collect();
    let set_b: HashSet<&str> = b.split_whitespace().collect();
    if set_a.is_empty() || set_b.is_empty() {
        return 0.0;
    }
    let inter = set_a.intersection(&set_b).count() as f64;
    let union = set_a.union(&set_b).count() as f64;
    inter / union
}

fn pair_similarity(a: &str, b: &str) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let jw = jaro_winkler(a, b);
    let lev = normalized_levenshtein(a, b);
    let tok = token_jaccard(a, b);
    // Combinação balanceada para nomes de músicas
    (lev * 0.45) + (jw * 0.30) + (tok * 0.25)
}

fn compute_track_file_score(track: &PlaylistTrack, file: &LocalAudioFile) -> f64 {
    let yt_norm = normalize_basic(&track.title);
    let yt_with_artist = if !track.artist.is_empty() {
        Some(normalize_basic(&format!("{} {}", track.artist, track.title)))
    } else {
        None
    };
    let yt_title_part = split_artist_title(&track.title).map(|(_, t)| normalize_basic(&t));

    let mut best = pair_similarity(&yt_norm, &file.norm_full);
    best = best.max(pair_similarity(&yt_norm, &file.norm_no_track_num));

    if let Some(ref yt_art) = yt_with_artist {
        best = best.max(pair_similarity(yt_art, &file.norm_full));
        best = best.max(pair_similarity(yt_art, &file.norm_no_track_num));
    }

    // Se um lado tem "Artista - Título" e o outro só "Título", compara os títulos (leve penalidade para evitar falso positivo)
    if let Some(ref f_title) = file.norm_title_part {
        let s = pair_similarity(&yt_norm, f_title) * 0.94;
        best = best.max(s);
    }
    if let Some(ref y_title) = yt_title_part {
        let s1 = pair_similarity(y_title, &file.norm_no_track_num) * 0.94;
        best = best.max(s1);
        if let Some(ref f_title) = file.norm_title_part {
            let s2 = pair_similarity(y_title, f_title) * 0.92;
            best = best.max(s2);
        }
    }

    best
}

fn detect_patterns(tracks: &[PlaylistTrack], files: &[LocalAudioFile]) -> (String, String) {
    let yt_has_dash = tracks
        .iter()
        .filter(|t| split_artist_title(&t.title).is_some())
        .count();
    let yt_pattern = if tracks.is_empty() {
        "Vazia".to_string()
    } else if yt_has_dash * 2 >= tracks.len() {
        "Artista - Música".to_string()
    } else {
        "Título da Música (canal separado)".to_string()
    };

    let f_has_num = files
        .iter()
        .filter(|f| re_track_num().is_match(&f.stem))
        .count();
    let f_has_dash = files
        .iter()
        .filter(|f| f.norm_title_part.is_some())
        .count();
    let f_has_id = files
        .iter()
        .filter(|f| re_yt_id().is_match(&f.stem))
        .count();

    let mut parts = Vec::new();
    if !files.is_empty() {
        if f_has_num * 2 >= files.len() {
            parts.push("Nº Faixa");
        }
        if f_has_dash * 2 >= files.len() {
            parts.push("Artista - Música");
        } else {
            parts.push("Título da Música");
        }
        if f_has_id * 3 >= files.len() {
            parts.push("[ID YouTube]");
        }
    }
    let folder_pattern = if parts.is_empty() {
        "Nenhum arquivo encontrado".to_string()
    } else {
        parts.join(" + ")
    };

    (yt_pattern, folder_pattern)
}

/// Faz a correspondência 1-para-1 entre a playlist do YouTube e os arquivos da pasta.
pub fn analyze_matches(
    tracks: &[PlaylistTrack],
    files: &[LocalAudioFile],
    cutoff: f64,
    spacing: SpacingMode,
    reverse_order: bool,
) -> AnalysisResult {
    let mut candidates: Vec<(usize, usize, f64)> = Vec::new();
    for (ti, track) in tracks.iter().enumerate() {
        for (fi, file) in files.iter().enumerate() {
            let score = compute_track_file_score(track, file);
            if score >= cutoff {
                candidates.push((ti, fi, score));
            }
        }
    }

    // Ordena do maior score para o menor; empate favorece ordem da playlist
    candidates.sort_by(|a, b| {
        b.2.partial_cmp(&a.2)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });

    let mut assigned_track = vec![false; tracks.len()];
    let mut assigned_file = vec![false; files.len()];
    let mut track_match: Vec<Option<(usize, f64)>> = vec![None; tracks.len()];

    for (ti, fi, score) in candidates {
        if !assigned_track[ti] && !assigned_file[fi] {
            assigned_track[ti] = true;
            assigned_file[fi] = true;
            track_match[ti] = Some((fi, score));
        }
    }

    let now = Local::now();
    let total = tracks.len();
    let mut rows = Vec::with_capacity(total);
    let mut matched_count = 0;

    for (i, track) in tracks.iter().enumerate() {
        let offset_idx = if reverse_order {
            total.saturating_sub(1 + i)
        } else {
            i
        };
        let planned_date = match spacing {
            SpacingMode::Days => now - Duration::days(offset_idx as i64),
            SpacingMode::Hours => now - Duration::hours(offset_idx as i64),
            SpacingMode::Seconds => now - Duration::seconds((offset_idx as i64) * 5),
        };

        if let Some((fi, score)) = track_match[i] {
            matched_count += 1;
            rows.push(MatchRow {
                playlist_index: track.index,
                yt_title: track.title.clone(),
                yt_artist: track.artist.clone(),
                matched_file: Some(files[fi].clone()),
                score,
                planned_date: Some(planned_date),
                apply_status: None,
            });
        } else {
            rows.push(MatchRow {
                playlist_index: track.index,
                yt_title: track.title.clone(),
                yt_artist: track.artist.clone(),
                matched_file: None,
                score: 0.0,
                planned_date: None,
                apply_status: None,
            });
        }
    }

    let (yt_pattern, folder_pattern) = detect_patterns(tracks, files);
    let summary = PatternSummary {
        yt_pattern,
        folder_pattern,
        total_yt: tracks.len(),
        total_files: files.len(),
        matched_count,
        unmatched_count: tracks.len().saturating_sub(matched_count),
    };

    AnalysisResult { rows, summary }
}

/// Aplica as datas de modificação e acesso em todos os arquivos correspondidos.
pub fn apply_timestamps(rows: &mut [MatchRow]) -> (usize, usize, usize) {
    let mut adjusted = 0;
    let mut ignored = 0;
    let mut errors = 0;

    for row in rows.iter_mut() {
        match (&row.matched_file, row.planned_date) {
            (Some(file), Some(dt)) => {
                let sys_time: SystemTime = dt.into();
                let times = FileTimes::new()
                    .set_accessed(sys_time)
                    .set_modified(sys_time);
                let res = fs::OpenOptions::new()
                    .write(true)
                    .open(&file.path)
                    .and_then(|f| f.set_times(times));
                match res {
                    Ok(()) => {
                        row.apply_status = Some(Ok(()));
                        adjusted += 1;
                    }
                    Err(e) => {
                        row.apply_status = Some(Err(e.to_string()));
                        errors += 1;
                    }
                }
            }
            _ => {
                ignored += 1;
            }
        }
    }

    (adjusted, ignored, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalization_and_matching() {
        let tracks = vec![
            PlaylistTrack {
                index: 1,
                title: "MC João - Baile de Favela (Official Music Video)".into(),
                artist: "Canal KondZilla".into(),
            },
            PlaylistTrack {
                index: 2,
                title: "IMITADORA FUNK (Slowed)".into(),
                artist: "wither - Topic".into(),
            },
        ];

        let files = vec![
            LocalAudioFile {
                path: PathBuf::from("01 - Baile de Favela.mp3"),
                file_name: "01 - Baile de Favela.mp3".into(),
                stem: "01 - Baile de Favela".into(),
                norm_full: normalize_basic("01 - Baile de Favela"),
                norm_no_track_num: normalize_basic(&strip_track_number("01 - Baile de Favela")),
                norm_title_part: None,
            },
            LocalAudioFile {
                path: PathBuf::from("wither - IMITADORA FUNK (Slowed) [oR_5z3zWv_U].mp3"),
                file_name: "wither - IMITADORA FUNK (Slowed) [oR_5z3zWv_U].mp3".into(),
                stem: "wither - IMITADORA FUNK (Slowed) [oR_5z3zWv_U]".into(),
                norm_full: normalize_basic("wither - IMITADORA FUNK (Slowed) [oR_5z3zWv_U]"),
                norm_no_track_num: normalize_basic("wither - IMITADORA FUNK (Slowed) [oR_5z3zWv_U]"),
                norm_title_part: Some(normalize_basic("IMITADORA FUNK (Slowed)")),
            },
        ];

        let res = analyze_matches(&tracks, &files, 0.6, SpacingMode::Days, false);
        assert_eq!(res.summary.matched_count, 2);
        assert_eq!(
            res.rows[0].matched_file.as_ref().unwrap().file_name,
            "01 - Baile de Favela.mp3"
        );
        assert_eq!(
            res.rows[1].matched_file.as_ref().unwrap().file_name,
            "wither - IMITADORA FUNK (Slowed) [oR_5z3zWv_U].mp3"
        );
    }
}
