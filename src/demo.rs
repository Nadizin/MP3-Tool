//! Dados ilustrativos ativados exclusivamente via `--demo` para captura de screenshots.
//! Nenhuma chamada de rede ou escrita em disco é executada nesse modo.

use std::path::PathBuf;

use chrono::{Duration, Local};
use eframe::egui::{self, ColorImage};

use crate::downloader::TrackDownloadState;
use crate::integrity::{AudioHealthReport, FileHealthEntry, HealthStatus};
use crate::matcher::{
    AnalysisResult, LocalAudioFile, MatchRow, PatternSummary, SpacingMode,
};
use crate::metadata_enricher::{CurrentTags, EnrichItem, FetchedMetadata};
use crate::tagger::LibraryEntry;
use crate::youtube::{FetchEngine, PlaylistResult, PlaylistTrack};
use crate::ytdlp::EngineStatus;
use crate::DownloadRowItem;

pub fn demo_engine_status() -> EngineStatus {
    EngineStatus {
        ytdlp_installed: true,
        ytdlp_version: Some("2026.12.01".into()),
        ytdlp_path: PathBuf::from("yt-dlp.exe"),
        ffmpeg_installed: true,
        ffmpeg_path: Some(PathBuf::from("ffmpeg.exe")),
        ffmpeg_is_system: false,
    }
}

pub fn demo_tracks() -> Vec<PlaylistTrack> {
    let items = [
        ("Daft Punk", "Instant Crush (ft. Julian Casablancas)", 337, "d1"),
        ("Tame Impala", "The Less I Know The Better", 216, "d2"),
        ("Tim Maia", "Azul da Cor do Mar", 198, "d3"),
        ("Fleetwood Mac", "Dreams (2004 Remaster)", 257, "d4"),
        ("Arctic Monkeys", "Do I Wanna Know?", 272, "d5"),
        ("Gorillaz", "Feel Good Inc.", 222, "d6"),
        ("The Weeknd", "Blinding Lights", 200, "d7"),
        ("Djavan", "Flor de Lis", 232, "d8"),
        ("MGMT", "Little Dark Age", 300, "d9"),
        ("Lorde", "Green Light", 234, "d10"),
    ];
    items
        .iter()
        .enumerate()
        .map(|(i, (artist, title, dur, id))| PlaylistTrack {
            index: i + 1,
            video_id: id.to_string(),
            url: format!("https://www.youtube.com/watch?v={}", id),
            title: format!("{} - {}", artist, title),
            artist: artist.to_string(),
            duration_secs: Some(*dur),
            thumbnail_url: None,
        })
        .collect()
}

pub fn demo_download_items() -> Vec<DownloadRowItem> {
    let tracks = demo_tracks();
    let states = [
        (true, false, TrackDownloadState::Done(PathBuf::from("Daft Punk - Instant Crush.mp3"))),
        (true, false, TrackDownloadState::Done(PathBuf::from("Tame Impala - The Less I Know The Better.mp3"))),
        (true, false, TrackDownloadState::Downloading(0.68)),
        (true, false, TrackDownloadState::Converting),
        (true, false, TrackDownloadState::Queued),
        (false, true, TrackDownloadState::Skipped("Já existe".into())),
        (true, false, TrackDownloadState::Queued),
        (false, true, TrackDownloadState::Skipped("Já existe".into())),
        (true, false, TrackDownloadState::Queued),
        (true, false, TrackDownloadState::Queued),
    ];
    tracks
        .into_iter()
        .zip(states)
        .map(|(track, (selected, already_exists, state))| DownloadRowItem {
            track,
            selected,
            already_exists,
            state,
        })
        .collect()
}

pub fn demo_organize_result() -> (PlaylistResult, AnalysisResult, FetchEngine) {
    let tracks = demo_tracks();
    let now = Local::now();
    let rows = tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let missing = i == 4 || i == 9;
            let score = match i {
                0 => 0.98,
                1 => 0.94,
                2 => 0.91,
                3 => 0.84,
                5 => 0.96,
                6 => 0.77,
                7 => 0.89,
                8 => 0.68,
                _ => 0.0,
            };
            let matched_file = if missing {
                None
            } else {
                let clean = format!("{}.mp3", t.title.replace(" (2004 Remaster)", "").replace(" (ft. Julian Casablancas)", "").trim_end_matches('.'));
                Some(LocalAudioFile {
                    path: PathBuf::from(format!("C:\\Musicas\\Playlist Noite\\{}", clean)),
                    file_name: clean,
                    stem: t.title.clone(),
                    norm_full: String::new(),
                    norm_no_track_num: String::new(),
                    norm_title_part: None,
                    tokens_full: Vec::new(),
                    tokens_no_num: Vec::new(),
                    tokens_title: None,
                })
            };
            let apply_status = if !missing && i < 3 {
                Some(Ok(()))
            } else {
                None
            };
            MatchRow {
                playlist_index: t.index,
                yt_title: t.title.clone(),
                yt_artist: t.artist.clone(),
                matched_file,
                score,
                planned_date: if missing {
                    None
                } else {
                    Some(now - Duration::days(i as i64))
                },
                apply_status,
            }
        })
        .collect();

    let pl = PlaylistResult {
        playlist_title: "Playlist Noite (exemplo)".into(),
        is_single_video: false,
        tracks,
    };
    let res = AnalysisResult {
        rows,
        summary: PatternSummary {
            yt_pattern: "Artista - Música".into(),
            folder_pattern: "Artista - Música".into(),
            total_yt: 10,
            total_files: 8,
            matched_count: 8,
            unmatched_count: 2,
        },
    };
    let _ = SpacingMode::Days;
    (pl, res, FetchEngine::Native)
}

pub fn demo_metadata_items() -> Vec<EnrichItem> {
    vec![
        EnrichItem {
            path: PathBuf::from("C:\\Musicas\\01_daft_punk_instant_crush.mp3"),
            file_name: "01_daft_punk_instant_crush.mp3".into(),
            current: CurrentTags {
                title: String::new(),
                artist: String::new(),
                album: String::new(),
                year: None,
                genre: String::new(),
                track: None,
                has_cover: false,
            },
            found: Some(FetchedMetadata {
                title: "Instant Crush".into(),
                artist: "Daft Punk".into(),
                album: "Random Access Memories".into(),
                year: Some(2013),
                genre: Some("Electronic".into()),
                track: Some(5),
                total_tracks: Some(13),
                cover_url: Some("demo://cover1".into()),
                source: "iTunes".into(),
                confidence: 0.96,
            }),
            selected: true,
            apply_status: None,
        },
        EnrichItem {
            path: PathBuf::from("C:\\Musicas\\tim_maia_azul_cor_do_mar.mp3"),
            file_name: "tim_maia_azul_cor_do_mar.mp3".into(),
            current: CurrentTags {
                title: "Azul da Cor do Mar".into(),
                artist: String::new(),
                album: String::new(),
                year: None,
                genre: String::new(),
                track: None,
                has_cover: false,
            },
            found: Some(FetchedMetadata {
                title: "Azul da Cor do Mar".into(),
                artist: "Tim Maia".into(),
                album: "Tim Maia".into(),
                year: Some(1970),
                genre: Some("MPB".into()),
                track: Some(2),
                total_tracks: Some(12),
                cover_url: Some("demo://cover2".into()),
                source: "iTunes".into(),
                confidence: 0.92,
            }),
            selected: true,
            apply_status: Some(Ok(())),
        },
        EnrichItem {
            path: PathBuf::from("C:\\Musicas\\tame_impala_less_i_know.mp3"),
            file_name: "tame_impala_less_i_know.mp3".into(),
            current: CurrentTags {
                title: String::new(),
                artist: "Tame Impala".into(),
                album: String::new(),
                year: None,
                genre: String::new(),
                track: None,
                has_cover: false,
            },
            found: Some(FetchedMetadata {
                title: "The Less I Know The Better".into(),
                artist: "Tame Impala".into(),
                album: "Currents".into(),
                year: Some(2015),
                genre: Some("Psychedelic Pop".into()),
                track: Some(7),
                total_tracks: Some(13),
                cover_url: Some("demo://cover3".into()),
                source: "Deezer".into(),
                confidence: 0.87,
            }),
            selected: true,
            apply_status: None,
        },
        EnrichItem {
            path: PathBuf::from("C:\\Musicas\\fleetwood_mac_dreams.mp3"),
            file_name: "fleetwood_mac_dreams.mp3".into(),
            current: CurrentTags {
                title: "Dreams".into(),
                artist: "Fleetwood Mac".into(),
                album: String::new(),
                year: None,
                genre: String::new(),
                track: None,
                has_cover: false,
            },
            found: Some(FetchedMetadata {
                title: "Dreams".into(),
                artist: "Fleetwood Mac".into(),
                album: "Rumours".into(),
                year: Some(1977),
                genre: Some("Rock".into()),
                track: Some(2),
                total_tracks: Some(11),
                cover_url: None,
                source: "iTunes".into(),
                confidence: 0.94,
            }),
            selected: true,
            apply_status: None,
        },
        EnrichItem {
            path: PathBuf::from("C:\\Musicas\\faixa_gravacao_ao_vivo_03.mp3"),
            file_name: "faixa_gravacao_ao_vivo_03.mp3".into(),
            current: CurrentTags {
                title: String::new(),
                artist: String::new(),
                album: String::new(),
                year: None,
                genre: String::new(),
                track: None,
                has_cover: false,
            },
            found: Some(FetchedMetadata {
                title: "faixa gravacao ao vivo 03".into(),
                artist: String::new(),
                album: String::new(),
                year: None,
                genre: None,
                track: None,
                total_tracks: None,
                cover_url: None,
                source: "Arquivo".into(),
                confidence: 0.45,
            }),
            selected: false,
            apply_status: None,
        },
    ]
}

pub fn demo_health_report() -> AudioHealthReport {
    let entries = vec![
        FileHealthEntry {
            path: PathBuf::from("C:\\Musicas\\audio_incompleto_04.mp3"),
            file_name: "audio_incompleto_04.mp3".into(),
            size_bytes: 1_120_000,
            duration_secs: Some(42),
            bitrate_kbps: Some(64),
            has_cover: false,
            cover_is_square: false,
            has_basic_tags: false,
            status: HealthStatus::Corrupted,
            issues: vec!["Fluxo corrompido (4 erros de frame)".into(), "Bitrate baixo (64 kbps)".into()],
            is_duplicate: false,
            selected: true,
        },
        FileHealthEntry {
            path: PathBuf::from("C:\\Musicas\\download_falhou.mp3"),
            file_name: "download_falhou.mp3".into(),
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
        },
        FileHealthEntry {
            path: PathBuf::from("C:\\Musicas\\Gorillaz - Feel Good Inc (copy).mp3"),
            file_name: "Gorillaz - Feel Good Inc (copy).mp3".into(),
            size_bytes: 8_940_000,
            duration_secs: Some(222),
            bitrate_kbps: Some(320),
            has_cover: true,
            cover_is_square: true,
            has_basic_tags: true,
            status: HealthStatus::Warning,
            issues: vec!["Possível duplicado".into()],
            is_duplicate: true,
            selected: false,
        },
        FileHealthEntry {
            path: PathBuf::from("C:\\Musicas\\MGMT - Little Dark Age.mp3"),
            file_name: "MGMT - Little Dark Age.mp3".into(),
            size_bytes: 11_800_000,
            duration_secs: Some(300),
            bitrate_kbps: Some(320),
            has_cover: true,
            cover_is_square: false,
            has_basic_tags: true,
            status: HealthStatus::Warning,
            issues: vec!["Capa retangular (1280x720)".into()],
            is_duplicate: false,
            selected: false,
        },
        FileHealthEntry {
            path: PathBuf::from("C:\\Musicas\\Daft Punk - Instant Crush.mp3"),
            file_name: "Daft Punk - Instant Crush.mp3".into(),
            size_bytes: 13_480_000,
            duration_secs: Some(337),
            bitrate_kbps: Some(320),
            has_cover: true,
            cover_is_square: true,
            has_basic_tags: true,
            status: HealthStatus::Ok,
            issues: Vec::new(),
            is_duplicate: false,
            selected: false,
        },
        FileHealthEntry {
            path: PathBuf::from("C:\\Musicas\\Tame Impala - The Less I Know The Better.mp3"),
            file_name: "Tame Impala - The Less I Know The Better.mp3".into(),
            size_bytes: 8_640_000,
            duration_secs: Some(216),
            bitrate_kbps: Some(320),
            has_cover: true,
            cover_is_square: true,
            has_basic_tags: true,
            status: HealthStatus::Ok,
            issues: Vec::new(),
            is_duplicate: false,
            selected: false,
        },
        FileHealthEntry {
            path: PathBuf::from("C:\\Musicas\\Tim Maia - Azul da Cor do Mar.mp3"),
            file_name: "Tim Maia - Azul da Cor do Mar.mp3".into(),
            size_bytes: 7_920_000,
            duration_secs: Some(198),
            bitrate_kbps: Some(320),
            has_cover: true,
            cover_is_square: true,
            has_basic_tags: true,
            status: HealthStatus::Ok,
            issues: Vec::new(),
            is_duplicate: false,
            selected: false,
        },
    ];
    AudioHealthReport {
        folder: PathBuf::from("C:\\Musicas\\Playlist Noite"),
        total: entries.len(),
        ok_count: 3,
        warning_count: 2,
        corrupted_count: 2,
        duplicate_count: 1,
        entries,
    }
}

pub fn demo_library_entries() -> Vec<LibraryEntry> {
    vec![
        LibraryEntry {
            path: PathBuf::from("C:\\Musicas\\Daft Punk - Instant Crush.mp3"),
            file_name: "Daft Punk - Instant Crush.mp3".into(),
            title: "Instant Crush".into(),
            artist: "Daft Punk".into(),
            album: "Random Access Memories".into(),
            track: Some(5),
            cover_dims: Some((800, 800)),
            cover_is_square: true,
            suggested_clean_name: None,
        },
        LibraryEntry {
            path: PathBuf::from("C:\\Musicas\\MGMT - Little Dark Age (Official Video) [rtL5oMyBHPs].mp3"),
            file_name: "MGMT - Little Dark Age (Official Video) [rtL5oMyBHPs].mp3".into(),
            title: "Little Dark Age".into(),
            artist: "MGMT".into(),
            album: "Little Dark Age".into(),
            track: Some(3),
            cover_dims: Some((1280, 720)),
            cover_is_square: false,
            suggested_clean_name: Some("MGMT - Little Dark Age.mp3".into()),
        },
        LibraryEntry {
            path: PathBuf::from("C:\\Musicas\\02 - Fleetwood Mac - Dreams.mp3"),
            file_name: "02 - Fleetwood Mac - Dreams.mp3".into(),
            title: "Dreams".into(),
            artist: "Fleetwood Mac".into(),
            album: "Rumours".into(),
            track: Some(2),
            cover_dims: Some((600, 600)),
            cover_is_square: true,
            suggested_clean_name: None,
        },
        LibraryEntry {
            path: PathBuf::from("C:\\Musicas\\Tim Maia - Azul da Cor do Mar [lyrics].mp3"),
            file_name: "Tim Maia - Azul da Cor do Mar [lyrics].mp3".into(),
            title: "Azul da Cor do Mar".into(),
            artist: "Tim Maia".into(),
            album: "Tim Maia (1970)".into(),
            track: Some(2),
            cover_dims: None,
            cover_is_square: false,
            suggested_clean_name: Some("Tim Maia - Azul da Cor do Mar.mp3".into()),
        },
        LibraryEntry {
            path: PathBuf::from("C:\\Musicas\\Arctic Monkeys - Do I Wanna Know.mp3"),
            file_name: "Arctic Monkeys - Do I Wanna Know.mp3".into(),
            title: "Do I Wanna Know?".into(),
            artist: "Arctic Monkeys".into(),
            album: "AM".into(),
            track: Some(1),
            cover_dims: Some((1280, 720)),
            cover_is_square: false,
            suggested_clean_name: None,
        },
    ]
}

/// Gera uma arte de capa de álbum minimalista 1:1 (vinil + anéis concêntricos)
/// para prévia visual nítida no modo `--demo`.
pub fn generate_demo_cover_texture(ctx: &egui::Context, id: &str, seed: u8) -> egui::TextureHandle {
    let size = 160usize;
    let mut pixels = vec![0u8; size * size * 4];
    let (bg_r, bg_g, bg_b, ac_r, ac_g, ac_b) = match seed % 3 {
        0 => (19, 25, 32, 34, 197, 94),   // Obsidian + Emerald
        1 => (26, 30, 38, 217, 119, 6),   // Slate + Amber
        _ => (18, 28, 36, 56, 189, 248),  // Deep teal + Sky
    };

    let c = (size as f32) * 0.5;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - c;
            let dy = y as f32 - c;
            let dist = (dx * dx + dy * dy).sqrt();
            let (mut r, mut g, mut b) = (bg_r as f32, bg_g as f32, bg_b as f32);

            // Sulcos discretos de disco de vinil
            if dist > 26.0 && dist < 66.0 {
                let ring = ((dist * 1.4).sin() * 0.5 + 0.5) * 14.0;
                r = (14.0 + ring).min(255.0);
                g = (16.0 + ring).min(255.0);
                b = (21.0 + ring).min(255.0);
            } else if dist <= 26.0 && dist > 6.0 {
                r = ac_r as f32;
                g = ac_g as f32;
                b = ac_b as f32;
            } else if dist <= 6.0 {
                r = 14.0;
                g = 16.0;
                b = 20.0;
            }

            let idx = (y * size + x) * 4;
            pixels[idx] = r as u8;
            pixels[idx + 1] = g as u8;
            pixels[idx + 2] = b as u8;
            pixels[idx + 3] = 255;
        }
    }

    let img = ColorImage::from_rgba_unmultiplied([size, size], &pixels);
    ctx.load_texture(id, img, egui::TextureOptions::LINEAR)
}
