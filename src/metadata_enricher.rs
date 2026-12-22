use std::fs::{self, FileTimes};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use id3::frame::{Picture, PictureType};
use id3::{Tag, TagLike, Version};
use reqwest::blocking::Client;
use serde_json::Value;
use strsim::normalized_levenshtein;

use crate::downloader::crop_cover_to_square;
use crate::matcher::{
    clean_artist_name, clean_display_title, normalize_basic, sanitize_filename, split_artist_title,
    strip_track_number,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnrichFilterMode {
    MissingMetadataOrCover,
    AllMp3s,
}

impl EnrichFilterMode {
    pub fn label(self) -> &'static str {
        match self {
            EnrichFilterMode::MissingMetadataOrCover => "Só sem metadados/capa",
            EnrichFilterMode::AllMp3s => "Todos os MP3s",
        }
    }
}

#[derive(Debug, Clone)]
pub struct EnrichOptions {
    pub overwrite_existing: bool,
    pub embed_cover_art: bool,
    pub rename_file_clean: bool,
}

#[derive(Debug, Clone, Default)]
pub struct CurrentTags {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub year: Option<i32>,
    pub genre: String,
    pub track: Option<u32>,
    pub has_cover: bool,
}

impl CurrentTags {
    pub fn is_missing_anything(&self) -> bool {
        self.title.trim().is_empty()
            || self.artist.trim().is_empty()
            || self.album.trim().is_empty()
            || !self.has_cover
    }

    pub fn summary_badge(&self) -> String {
        let mut miss = Vec::new();
        if self.title.trim().is_empty() {
            miss.push("título");
        }
        if self.artist.trim().is_empty() {
            miss.push("artista");
        }
        if self.album.trim().is_empty() {
            miss.push("álbum");
        }
        if !self.has_cover {
            miss.push("capa");
        }
        if miss.is_empty() {
            "Completo".to_string()
        } else {
            format!("Falta: {}", miss.join(", "))
        }
    }
}

#[derive(Debug, Clone)]
pub struct FetchedMetadata {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub track: Option<u32>,
    pub total_tracks: Option<u32>,
    pub cover_url: Option<String>,
    pub source: String,
    pub confidence: f64,
}

#[derive(Debug, Clone)]
pub struct EnrichItem {
    pub path: PathBuf,
    pub file_name: String,
    pub current: CurrentTags,
    pub found: Option<FetchedMetadata>,
    pub selected: bool,
    pub apply_status: Option<Result<(), String>>,
}

#[derive(Debug, Clone)]
pub enum EnrichEvent {
    Progress {
        done: usize,
        total: usize,
        current_file: String,
    },
    Finished(Vec<EnrichItem>),
    ApplyProgress {
        done: usize,
        total: usize,
    },
    ApplyDone {
        updated: usize,
        skipped: usize,
        errors: usize,
        results: Vec<(usize, Result<Option<PathBuf>, String>)>,
    },
    Error(String),
}

fn read_current_tags(path: &Path) -> CurrentTags {
    match Tag::read_from_path(path) {
        Ok(tag) => CurrentTags {
            title: tag.title().unwrap_or("").trim().to_string(),
            artist: tag.artist().unwrap_or("").trim().to_string(),
            album: tag.album().unwrap_or("").trim().to_string(),
            year: tag.year(),
            genre: tag.genre().unwrap_or("").trim().to_string(),
            track: tag.track(),
            has_cover: tag.pictures().next().is_some(),
        },
        Err(_) => CurrentTags::default(),
    }
}

fn build_search_query(file_stem: &str, current: &CurrentTags) -> String {
    if !current.artist.is_empty() && !current.title.is_empty() {
        return format!("{} {}", current.artist, current.title);
    }
    let no_num = strip_track_number(file_stem);
    let cleaned = clean_display_title(&no_num);
    if !current.artist.is_empty() && !cleaned.is_empty() {
        format!("{} {}", current.artist, cleaned)
    } else if !cleaned.is_empty() {
        cleaned
    } else {
        no_num
    }
}

fn score_candidate(query_norm: &str, artist: &str, title: &str) -> f64 {
    if query_norm.is_empty() {
        return 0.5;
    }
    let combined = normalize_basic(&format!("{} {}", artist, title));
    let reversed = normalize_basic(&format!("{} {}", title, artist));
    let only_title = normalize_basic(title);

    let s1 = normalized_levenshtein(query_norm, &combined);
    let s2 = normalized_levenshtein(query_norm, &reversed);
    let s3 = normalized_levenshtein(query_norm, &only_title) * 0.90;

    s1.max(s2).max(s3)
}

pub fn parse_itunes_response(json: &Value, query: &str) -> Option<FetchedMetadata> {
    let results = json.get("results")?.as_array()?;
    let q_norm = normalize_basic(query);

    let mut best: Option<FetchedMetadata> = None;
    for r in results {
        let title = r
            .get("trackName")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let artist = r
            .get("artistName")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if title.is_empty() || artist.is_empty() {
            continue;
        }
        let album = r
            .get("collectionName")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let year = r
            .get("releaseDate")
            .and_then(|v| v.as_str())
            .and_then(|s| s.get(0..4))
            .and_then(|s| s.parse::<i32>().ok());
        let genre = r
            .get("primaryGenreName")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let track = r
            .get("trackNumber")
            .and_then(|v| v.as_u64())
            .map(|n| n as u32);
        let total_tracks = r
            .get("trackCount")
            .and_then(|v| v.as_u64())
            .map(|n| n as u32);
        let cover_url = r
            .get("artworkUrl100")
            .and_then(|v| v.as_str())
            .map(|u| u.replace("100x100bb", "600x600bb"));

        let confidence = score_candidate(&q_norm, &artist, &title);
        let cand = FetchedMetadata {
            title,
            artist,
            album,
            year,
            genre,
            track,
            total_tracks,
            cover_url,
            source: "iTunes".to_string(),
            confidence,
        };

        if best
            .as_ref()
            .map(|b| cand.confidence > b.confidence)
            .unwrap_or(true)
        {
            best = Some(cand);
        }
    }
    best
}

pub fn parse_deezer_response(json: &Value, query: &str) -> Option<FetchedMetadata> {
    let data = json.get("data")?.as_array()?;
    let q_norm = normalize_basic(query);

    let mut best: Option<FetchedMetadata> = None;
    for r in data {
        let title = r
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let artist = r
            .get("artist")
            .and_then(|a| a.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if title.is_empty() || artist.is_empty() {
            continue;
        }
        let album_obj = r.get("album");
        let album = album_obj
            .and_then(|a| a.get("title"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let cover_url = album_obj
            .and_then(|a| {
                a.get("cover_big")
                    .or_else(|| a.get("cover_xl"))
                    .or_else(|| a.get("cover_medium"))
            })
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let confidence = score_candidate(&q_norm, &artist, &title);
        let cand = FetchedMetadata {
            title,
            artist,
            album,
            year: None,
            genre: None,
            track: None,
            total_tracks: None,
            cover_url,
            source: "Deezer".to_string(),
            confidence,
        };

        if best
            .as_ref()
            .map(|b| cand.confidence > b.confidence)
            .unwrap_or(true)
        {
            best = Some(cand);
        }
    }
    best
}

pub fn fallback_from_filename(file_stem: &str) -> Option<FetchedMetadata> {
    let cleaned = clean_display_title(&strip_track_number(file_stem));
    if cleaned.is_empty() {
        return None;
    }
    let (artist, title) = if let Some((a, t)) = split_artist_title(&cleaned) {
        (clean_artist_name(&a), clean_display_title(&t))
    } else {
        (String::new(), cleaned)
    };
    Some(FetchedMetadata {
        title,
        artist,
        album: String::new(),
        year: None,
        genre: None,
        track: None,
        total_tracks: None,
        cover_url: None,
        source: "Arquivo".to_string(),
        confidence: 0.45,
    })
}

fn build_http_client() -> Result<Client, String> {
    Client::builder()
        .user_agent("MP3Tool/2.1")
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| format!("Erro ao criar cliente HTTP: {}", e))
}

fn search_online(client: &Client, query: &str) -> Option<FetchedMetadata> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }

    // Fonte 1: iTunes Search API (completa: título, artista, álbum, ano, gênero, faixa, capa 600x600)
    let itunes_best = client
        .get("https://itunes.apple.com/search")
        .query(&[("term", q), ("media", "music"), ("entity", "song"), ("limit", "5")])
        .send()
        .ok()
        .filter(|r| r.status().is_success())
        .and_then(|r| r.json::<Value>().ok())
        .and_then(|j| parse_itunes_response(&j, q));

    if let Some(ref hit) = itunes_best {
        if hit.confidence >= 0.65 {
            return itunes_best;
        }
    }

    // Fonte 2: Deezer Public API (fallback / reforço)
    let deezer_best = client
        .get("https://api.deezer.com/search")
        .query(&[("q", q), ("limit", "5")])
        .send()
        .ok()
        .filter(|r| r.status().is_success())
        .and_then(|r| r.json::<Value>().ok())
        .and_then(|j| parse_deezer_response(&j, q));

    match (itunes_best, deezer_best) {
        (Some(i), Some(d)) => {
            if d.confidence > i.confidence {
                Some(d)
            } else {
                Some(i)
            }
        }
        (Some(i), None) => Some(i),
        (None, Some(d)) => Some(d),
        (None, None) => None,
    }
}

/// Busca manual de metadados para uma query customizada (usado pelo botão "Buscar novamente").
pub fn search_metadata_for_query(query: &str) -> Option<FetchedMetadata> {
    let client = build_http_client().ok()?;
    search_online(&client, query)
}

/// Escaneia uma pasta MP3 e busca metadados online para os arquivos elegíveis.
pub fn scan_and_fetch_metadata(
    folder: PathBuf,
    filter_mode: EnrichFilterMode,
    tx: Sender<EnrichEvent>,
    cancel: Arc<AtomicBool>,
) {
    let entries = match fs::read_dir(&folder) {
        Ok(e) => e,
        Err(e) => {
            let _ = tx.send(EnrichEvent::Error(format!(
                "Não foi possível abrir '{}': {}",
                folder.display(),
                e
            )));
            return;
        }
    };

    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        if ext != "mp3" {
            continue;
        }
        let current = read_current_tags(&path);
        if filter_mode == EnrichFilterMode::MissingMetadataOrCover && !current.is_missing_anything()
        {
            continue;
        }
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        candidates.push((path, file_name, current));
    }
    candidates.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));

    let total = candidates.len();
    if total == 0 {
        let _ = tx.send(EnrichEvent::Finished(Vec::new()));
        return;
    }

    let client = match build_http_client() {
        Ok(c) => c,
        Err(e) => {
            let _ = tx.send(EnrichEvent::Error(e));
            return;
        }
    };

    let mut out = Vec::with_capacity(total);
    for (idx, (path, file_name, current)) in candidates.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let _ = tx.send(EnrichEvent::Progress {
            done: idx,
            total,
            current_file: file_name.clone(),
        });

        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&file_name);
        let query = build_search_query(stem, &current);
        let found = search_online(&client, &query).or_else(|| fallback_from_filename(stem));
        let selected = found
            .as_ref()
            .map(|f| f.confidence >= 0.65 && f.source != "Arquivo")
            .unwrap_or(false);

        out.push(EnrichItem {
            path,
            file_name,
            current,
            found,
            selected,
            apply_status: None,
        });

        let _ = tx.send(EnrichEvent::Progress {
            done: idx + 1,
            total,
            current_file: out.last().map(|x| x.file_name.clone()).unwrap_or_default(),
        });
    }

    let _ = tx.send(EnrichEvent::Finished(out));
}

/// Grava metadados (e capa 1:1) em um único arquivo preservando a data de modificação original.
pub fn write_metadata_preserving_mtime(
    path: &Path,
    meta: &FetchedMetadata,
    overwrite_existing: bool,
    cover_bytes: Option<&[u8]>,
    rename_clean: bool,
) -> Result<Option<PathBuf>, String> {
    let orig_mtime: Option<SystemTime> = fs::metadata(path).ok().and_then(|m| m.modified().ok());

    let mut tag = Tag::read_from_path(path).unwrap_or_else(|_| Tag::with_version(Version::Id3v23));

    if !meta.title.trim().is_empty()
        && (overwrite_existing || tag.title().map(|s| s.trim().is_empty()).unwrap_or(true))
    {
        tag.set_title(meta.title.trim());
    }
    if !meta.artist.trim().is_empty()
        && (overwrite_existing || tag.artist().map(|s| s.trim().is_empty()).unwrap_or(true))
    {
        tag.set_artist(meta.artist.trim());
    }
    if !meta.album.trim().is_empty()
        && (overwrite_existing || tag.album().map(|s| s.trim().is_empty()).unwrap_or(true))
    {
        tag.set_album(meta.album.trim());
    }
    if let Some(y) = meta.year {
        if overwrite_existing || tag.year().is_none() {
            tag.set_year(y);
        }
    }
    if let Some(ref g) = meta.genre {
        if !g.trim().is_empty()
            && (overwrite_existing || tag.genre().map(|s| s.trim().is_empty()).unwrap_or(true))
        {
            tag.set_genre(g.trim());
        }
    }
    if let Some(t) = meta.track {
        if overwrite_existing || tag.track().is_none() {
            tag.set_track(t);
        }
    }
    if let Some(tt) = meta.total_tracks {
        if overwrite_existing || tag.total_tracks().is_none() {
            tag.set_total_tracks(tt);
        }
    }
    if let Some(bytes) = cover_bytes {
        let should_write_cover = overwrite_existing || tag.pictures().next().is_none();
        if should_write_cover {
            tag.remove_all_pictures();
            tag.add_frame(Picture {
                mime_type: "image/jpeg".to_string(),
                picture_type: PictureType::CoverFront,
                description: "Cover".to_string(),
                data: bytes.to_vec(),
            });
        }
    }

    tag.write_to_path(path, Version::Id3v23)
        .map_err(|e| format!("Erro ao gravar ID3v2.3: {}", e))?;

    // Restaura data de modificação original para não quebrar a ordem das playlists!
    if let Some(mt) = orig_mtime {
        let times = FileTimes::new().set_accessed(mt).set_modified(mt);
        if let Ok(f) = fs::OpenOptions::new().write(true).open(path) {
            let _ = f.set_times(times);
        }
    }

    // Renomeação limpa opcional
    if rename_clean && !meta.artist.trim().is_empty() && !meta.title.trim().is_empty() {
        if let Some(parent) = path.parent() {
            let clean_name = format!(
                "{}.mp3",
                sanitize_filename(&format!("{} - {}", meta.artist.trim(), meta.title.trim()))
            );
            let dest = parent.join(&clean_name);
            if dest != path && !dest.exists() && fs::rename(path, &dest).is_ok() {
                if let Some(mt) = orig_mtime {
                    let times = FileTimes::new().set_accessed(mt).set_modified(mt);
                    if let Ok(f) = fs::OpenOptions::new().write(true).open(&dest) {
                        let _ = f.set_times(times);
                    }
                }
                return Ok(Some(dest));
            }
        }
    }

    Ok(None)
}

/// Aplica metadados para todos os itens selecionados em background thread.
pub fn apply_enriched_metadata(
    items: Vec<(usize, PathBuf, FetchedMetadata)>,
    options: EnrichOptions,
    tx: Sender<EnrichEvent>,
    cancel: Arc<AtomicBool>,
) {
    let total = items.len();
    let client = build_http_client().ok();
    let mut updated = 0usize;
    let skipped = 0usize;
    let mut errors = 0usize;
    let mut results = Vec::with_capacity(total);

    for (pos, (idx, path, meta)) in items.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let cover_bytes = if options.embed_cover_art {
            meta.cover_url
                .as_deref()
                .and_then(|url| {
                    client
                        .as_ref()?
                        .get(url)
                        .send()
                        .ok()?
                        .error_for_status()
                        .ok()?
                        .bytes()
                        .ok()
                })
                .map(|b| crop_cover_to_square(&b).unwrap_or_else(|_| b.to_vec()))
        } else {
            None
        };

        let res = write_metadata_preserving_mtime(
            &path,
            &meta,
            options.overwrite_existing,
            cover_bytes.as_deref(),
            options.rename_file_clean,
        );
        match &res {
            Ok(_) => updated += 1,
            Err(_) => errors += 1,
        }
        results.push((idx, res));
        let _ = tx.send(EnrichEvent::ApplyProgress {
            done: pos + 1,
            total,
        });
    }

    let _ = tx.send(EnrichEvent::ApplyDone {
        updated,
        skipped,
        errors,
        results,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_parse_itunes_json() {
        let sample = json!({
            "results": [{
                "trackName": "Get Lucky",
                "artistName": "Daft Punk",
                "collectionName": "Random Access Memories",
                "releaseDate": "2013-04-19T07:00:00Z",
                "primaryGenreName": "Pop",
                "trackNumber": 8,
                "trackCount": 13,
                "artworkUrl100": "https://example.com/100x100bb.jpg"
            }]
        });
        let meta = parse_itunes_response(&sample, "Daft Punk Get Lucky").unwrap();
        assert_eq!(meta.title, "Get Lucky");
        assert_eq!(meta.artist, "Daft Punk");
        assert_eq!(meta.album, "Random Access Memories");
        assert_eq!(meta.year, Some(2013));
        assert_eq!(meta.genre.as_deref(), Some("Pop"));
        assert_eq!(meta.track, Some(8));
        assert_eq!(meta.total_tracks, Some(13));
        assert_eq!(
            meta.cover_url.as_deref(),
            Some("https://example.com/600x600bb.jpg")
        );
        assert!(meta.confidence > 0.9);
    }

    #[test]
    fn test_parse_deezer_json() {
        let sample = json!({
            "data": [{
                "title": "Instant Crush",
                "artist": { "name": "Daft Punk" },
                "album": {
                    "title": "Random Access Memories",
                    "cover_big": "https://cdn.example.com/500x500.jpg"
                }
            }]
        });
        let meta = parse_deezer_response(&sample, "Daft Punk Instant Crush").unwrap();
        assert_eq!(meta.title, "Instant Crush");
        assert_eq!(meta.source, "Deezer");
        assert_eq!(
            meta.cover_url.as_deref(),
            Some("https://cdn.example.com/500x500.jpg")
        );
    }

    #[test]
    fn test_fallback_from_filename() {
        let meta = fallback_from_filename("01 - Daft Punk - Get Lucky (Official Video)").unwrap();
        assert_eq!(meta.artist, "Daft Punk");
        assert_eq!(meta.title, "Get Lucky");
        assert_eq!(meta.source, "Arquivo");
    }

    #[test]
    fn test_preserve_existing_fields_and_mtime() {
        let tmp_dir = std::env::temp_dir().join("mp3tool_enrich_test");
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).unwrap();
        let file = tmp_dir.join("song.mp3");
        fs::write(&file, vec![0u8; 64]).unwrap();

        // Grava título inicial e define mtime antigo (2020-01-01)
        let mut init_tag = Tag::with_version(Version::Id3v23);
        init_tag.set_title("Meu Título Original");
        init_tag.write_to_path(&file, Version::Id3v23).unwrap();
        let old_time = SystemTime::UNIX_EPOCH + Duration::from_secs(1577836800);
        fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .set_times(FileTimes::new().set_modified(old_time))
            .unwrap();

        let fetched = FetchedMetadata {
            title: "Título Novo".into(),
            artist: "Artista Certo".into(),
            album: "Álbum Certo".into(),
            year: Some(2022),
            genre: Some("Rock".into()),
            track: Some(3),
            total_tracks: Some(10),
            cover_url: None,
            source: "iTunes".into(),
            confidence: 0.95,
        };

        write_metadata_preserving_mtime(&file, &fetched, false, None, false).unwrap();

        let after = Tag::read_from_path(&file).unwrap();
        assert_eq!(after.title(), Some("Meu Título Original")); // preservado!
        assert_eq!(after.artist(), Some("Artista Certo")); // preenchido!
        assert_eq!(after.album(), Some("Álbum Certo")); // preenchido!
        assert_eq!(after.year(), Some(2022));
        assert_eq!(after.genre(), Some("Rock"));
        assert_eq!(after.track(), Some(3));

        let mtime_after = fs::metadata(&file).unwrap().modified().unwrap();
        let diff = mtime_after
            .duration_since(old_time)
            .or_else(|e| Ok::<_, ()>(e.duration()))
            .unwrap();
        assert!(diff.as_secs() <= 2, "mtime deve ser preservado: {:?}", diff);

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
