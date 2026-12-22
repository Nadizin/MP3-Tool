use chrono::{DateTime, Duration, Local};
use deunicode::deunicode;
use regex::Regex;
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
    pub tokens_full: Vec<String>,
    pub tokens_no_num: Vec<String>,
    pub tokens_title: Option<Vec<String>>,
}

#[allow(dead_code)]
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

#[allow(dead_code)]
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
        Regex::new(
            r"(?i)\s*[\(\[](official\s*(music\s*)?(video|audio|lyric\s*video|visualizer)|audio\s*oficial|clipe\s*oficial|video\s*oficial|videoclipe\s*oficial|lyrics?|letra|visualizer|hd|4k|hq|explicit|clean|m/v|mv|official\s*hd\s*video|full\s*audio)[\)\]]",
        )
        .unwrap()
    })
}

fn re_multi_space() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s+").unwrap())
}

fn re_topic_suffix() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\s*-\s*topic\s*$").unwrap())
}

/// Remove ruído comum do YouTube preservando acentos e capitalização legível.
pub fn clean_display_title(raw: &str) -> String {
    let s = re_yt_id().replace_all(raw, " ");
    let s = re_noise_tags().replace_all(&s, " ");
    let s = s.replace('|', " - ");
    let s = re_multi_space().replace_all(s.trim(), " ");
    s.trim_matches(|c: char| c == '-' || c == ' ').to_string()
}

/// Limpa nome do artista/canal (remove `- Topic`, `VEVO`, `Official`, etc.).
pub fn clean_artist_name(raw: &str) -> String {
    let s = re_topic_suffix().replace(raw.trim(), "");
    let s = s.trim();
    let s = s
        .strip_suffix("VEVO")
        .or_else(|| s.strip_suffix(" Official"))
        .or_else(|| s.strip_suffix(" official"))
        .unwrap_or(s);
    re_multi_space().replace_all(s.trim(), " ").to_string()
}

/// Sanitiza um nome para uso seguro em nomes de arquivos (Windows / Linux / Android).
pub fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let collapsed = re_multi_space().replace_all(cleaned.trim(), " ");
    let trimmed = collapsed.trim_matches(|c: char| c == '.' || c == ' ' || c == '-');
    let mut out = trimmed.to_string();
    if out.chars().count() > 140 {
        out = out.chars().take(140).collect();
        out = out.trim().to_string();
    }
    if out.is_empty() {
        "Sem Titulo".to_string()
    } else {
        out
    }
}

/// Normaliza uma string removendo acentos, tags de ruído do YouTube e pontuação.
pub fn normalize_basic(input: &str) -> String {
    let ascii = deunicode(input);
    let no_id = re_yt_id().replace_all(&ascii, " ");
    let no_noise = re_noise_tags().replace_all(&no_id, " ");
    let cleaned: String = no_noise
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect();
    re_multi_space().replace_all(cleaned.trim(), " ").to_string()
}

pub fn sorted_tokens(norm: &str) -> Vec<String> {
    let mut toks: Vec<String> = norm
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    toks.sort();
    toks.dedup();
    toks
}

pub fn strip_track_number(input: &str) -> String {
    re_track_num().replace(input, "").to_string()
}

pub fn split_artist_title(input: &str) -> Option<(String, String)> {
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

        let tokens_full = sorted_tokens(&norm_full);
        let tokens_no_num = sorted_tokens(&norm_no_track_num);
        let tokens_title = norm_title_part.as_deref().map(sorted_tokens);

        files.push(LocalAudioFile {
            path,
            file_name,
            stem,
            norm_full,
            norm_no_track_num,
            norm_title_part,
            tokens_full,
            tokens_no_num,
            tokens_title,
        });
    }

    files.sort_by(|a, b| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()));
    Ok(files)
}

/// Interseção linear sem alocações sobre dois slices ordenados e deduplicados.
fn token_jaccard_sorted(a: &[String], b: &[String]) -> (f64, usize) {
    if a.is_empty() || b.is_empty() {
        return (0.0, 0);
    }
    let (mut i, mut j, mut inter) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Equal => {
                inter += 1;
                i += 1;
                j += 1;
            }
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
        }
    }
    let union = a.len() + b.len() - inter;
    (inter as f64 / union as f64, inter)
}

fn pair_similarity_fast(
    a: &str,
    tok_a: &[String],
    b: &str,
    tok_b: &[String],
    min_score: f64,
) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }

    let (tok, inter) = token_jaccard_sorted(tok_a, tok_b);
    let len_a = a.len();
    let len_b = b.len();
    let max_len = len_a.max(len_b) as f64;
    let min_len = len_a.min(len_b) as f64;
    let len_ratio = min_len / max_len;

    // Poda rápida: limite superior teórico antes de rodar Levenshtein / Jaro-Winkler
    if inter == 0 && len_ratio < 0.35 {
        return 0.0;
    }
    let upper_bound = (len_ratio * 0.45) + 0.30 + (tok * 0.25);
    if upper_bound < min_score {
        return 0.0;
    }

    let jw = jaro_winkler(a, b);
    // Segunda poda rápida usando Jaro-Winkler (mais barato que Levenshtein)
    if (len_ratio * 0.45) + (jw * 0.30) + (tok * 0.25) < min_score {
        return 0.0;
    }

    let lev = normalized_levenshtein(a, b);
    (lev * 0.45) + (jw * 0.30) + (tok * 0.25)
}

struct PreparedTrack {
    norm_title: String,
    tok_title: Vec<String>,
    norm_with_artist: Option<String>,
    tok_with_artist: Option<Vec<String>>,
    norm_title_part: Option<String>,
    tok_title_part: Option<Vec<String>>,
}

impl PreparedTrack {
    fn from_track(track: &PlaylistTrack) -> Self {
        let norm_title = normalize_basic(&track.title);
        let tok_title = sorted_tokens(&norm_title);

        let (norm_with_artist, tok_with_artist) = if !track.artist.is_empty() {
            let s = normalize_basic(&format!("{} {}", track.artist, track.title));
            let t = sorted_tokens(&s);
            (Some(s), Some(t))
        } else {
            (None, None)
        };

        let (norm_title_part, tok_title_part) = match split_artist_title(&track.title) {
            Some((_, tp)) => {
                let s = normalize_basic(&tp);
                let t = sorted_tokens(&s);
                (Some(s), Some(t))
            }
            None => (None, None),
        };

        Self {
            norm_title,
            tok_title,
            norm_with_artist,
            tok_with_artist,
            norm_title_part,
            tok_title_part,
        }
    }
}

fn compute_prepared_score(track: &PreparedTrack, file: &LocalAudioFile, cutoff: f64) -> f64 {
    let mut best = pair_similarity_fast(
        &track.norm_title,
        &track.tok_title,
        &file.norm_full,
        &file.tokens_full,
        cutoff,
    );
    best = best.max(pair_similarity_fast(
        &track.norm_title,
        &track.tok_title,
        &file.norm_no_track_num,
        &file.tokens_no_num,
        cutoff.max(best),
    ));

    if let (Some(ref yt_art), Some(ref yt_tok)) = (&track.norm_with_artist, &track.tok_with_artist)
    {
        best = best.max(pair_similarity_fast(
            yt_art,
            yt_tok,
            &file.norm_full,
            &file.tokens_full,
            cutoff.max(best),
        ));
        best = best.max(pair_similarity_fast(
            yt_art,
            yt_tok,
            &file.norm_no_track_num,
            &file.tokens_no_num,
            cutoff.max(best),
        ));
    }

    if let (Some(ref f_title), Some(ref f_tok)) = (&file.norm_title_part, &file.tokens_title) {
        let min_req = cutoff.max(best) / 0.94;
        let s = pair_similarity_fast(&track.norm_title, &track.tok_title, f_title, f_tok, min_req)
            * 0.94;
        best = best.max(s);
    }

    if let (Some(ref y_title), Some(ref y_tok)) = (&track.norm_title_part, &track.tok_title_part) {
        let min_req1 = cutoff.max(best) / 0.94;
        let s1 =
            pair_similarity_fast(y_title, y_tok, &file.norm_no_track_num, &file.tokens_no_num, min_req1)
                * 0.94;
        best = best.max(s1);

        if let (Some(ref f_title), Some(ref f_tok)) = (&file.norm_title_part, &file.tokens_title) {
            let min_req2 = cutoff.max(best) / 0.92;
            let s2 = pair_similarity_fast(y_title, y_tok, f_title, f_tok, min_req2) * 0.92;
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

/// Retorna o conjunto de índices (0-based) das faixas que já parecem existir na pasta.
pub fn find_existing_indices(tracks: &[PlaylistTrack], folder: &Path, cutoff: f64) -> Vec<bool> {
    let Ok(files) = scan_audio_folder(folder) else {
        return vec![false; tracks.len()];
    };
    let prepared: Vec<PreparedTrack> = tracks.iter().map(PreparedTrack::from_track).collect();
    prepared
        .iter()
        .map(|pt| {
            files
                .iter()
                .any(|f| compute_prepared_score(pt, f, cutoff) >= cutoff)
        })
        .collect()
}

/// Faz a correspondência 1-para-1 entre a playlist do YouTube e os arquivos da pasta.
pub fn analyze_matches(
    tracks: &[PlaylistTrack],
    files: &[LocalAudioFile],
    cutoff: f64,
    spacing: SpacingMode,
    reverse_order: bool,
) -> AnalysisResult {
    // Pré-computa todas as faixas uma única vez (ganho >20x em playlists grandes)
    let prepared_tracks: Vec<PreparedTrack> =
        tracks.iter().map(PreparedTrack::from_track).collect();

    let mut candidates: Vec<(usize, usize, f64)> = Vec::new();
    for (ti, pt) in prepared_tracks.iter().enumerate() {
        for (fi, file) in files.iter().enumerate() {
            let score = compute_prepared_score(pt, file, cutoff);
            if score >= cutoff {
                candidates.push((ti, fi, score));
            }
        }
    }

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
    use std::time::Instant;

    fn make_local(name: &str) -> LocalAudioFile {
        let stem = name.strip_suffix(".mp3").unwrap_or(name).to_string();
        let no_num = strip_track_number(&stem);
        let norm_full = normalize_basic(&stem);
        let norm_no_track_num = normalize_basic(&no_num);
        let norm_title_part = split_artist_title(&no_num).map(|(_, t)| normalize_basic(&t));
        let tokens_full = sorted_tokens(&norm_full);
        let tokens_no_num = sorted_tokens(&norm_no_track_num);
        let tokens_title = norm_title_part.as_deref().map(sorted_tokens);

        LocalAudioFile {
            path: PathBuf::from(name),
            file_name: name.to_string(),
            stem,
            norm_full,
            norm_no_track_num,
            norm_title_part,
            tokens_full,
            tokens_no_num,
            tokens_title,
        }
    }

    #[test]
    fn test_normalization_and_matching() {
        let tracks = vec![
            PlaylistTrack {
                index: 1,
                video_id: "abc".into(),
                url: String::new(),
                title: "MC João - Baile de Favela (Official Music Video)".into(),
                artist: "Canal KondZilla".into(),
                duration_secs: None,
                thumbnail_url: None,
            },
            PlaylistTrack {
                index: 2,
                video_id: "def".into(),
                url: String::new(),
                title: "IMITADORA FUNK (Slowed)".into(),
                artist: "wither - Topic".into(),
                duration_secs: None,
                thumbnail_url: None,
            },
        ];

        let files = vec![
            make_local("01 - Baile de Favela.mp3"),
            make_local("wither - IMITADORA FUNK (Slowed) [oR_5z3zWv_U].mp3"),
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

    #[test]
    fn test_clean_display_and_sanitize() {
        assert_eq!(
            clean_display_title("Artista - Música (Official Video) [dQw4w9WgXcQ]"),
            "Artista - Música"
        );
        assert_eq!(clean_artist_name("Daft Punk - Topic"), "Daft Punk");
        assert_eq!(sanitize_filename("AC/DC: Back*In?Black"), "AC DC Back In Black");
    }

    #[test]
    fn test_performance_200x200() {
        let tracks: Vec<PlaylistTrack> = (0..200)
            .map(|i| PlaylistTrack {
                index: i + 1,
                video_id: format!("vid{:08}", i),
                url: String::new(),
                title: format!("Artist {} - Song Title Number {} (Official Video)", i % 20, i),
                artist: format!("Artist {}", i % 20),
                duration_secs: Some(180),
                thumbnail_url: None,
            })
            .collect();
        let files: Vec<LocalAudioFile> = (0..200)
            .map(|i| make_local(&format!("{:03} - Artist {} - Song Title Number {}.mp3", i, i % 20, i)))
            .collect();

        let start = Instant::now();
        let res = analyze_matches(&tracks, &files, 0.6, SpacingMode::Days, false);
        let elapsed = start.elapsed();
        assert_eq!(res.summary.matched_count, 200);
        let max_ms = if cfg!(debug_assertions) { 6000 } else { 500 };
        assert!(elapsed.as_millis() < max_ms, "Muito lento: {:?}", elapsed);
    }
}
