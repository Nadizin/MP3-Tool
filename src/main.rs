#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod demo;
mod downloader;
mod integrity;
mod matcher;
mod metadata_enricher;
mod tagger;
mod youtube;
mod ytdlp;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Color32, Layout, Margin, RichText, Rounding, Sense, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};

use downloader::{
    run_download_queue, AudioQuality, DownloadEvent, DownloadOptions, FilenamePattern,
    TrackDownloadState,
};
use integrity::{
    delete_files, export_report_txt, quarantine_files, scan_folder_health, AudioHealthReport,
    HealthEvent, HealthStatus, ScanMode,
};
use matcher::{
    analyze_matches, apply_timestamps, find_existing_indices, scan_audio_folder, AnalysisResult,
    LocalAudioFile, SpacingMode,
};
use metadata_enricher::{
    apply_enriched_metadata, scan_and_fetch_metadata, search_metadata_for_query, EnrichEvent,
    EnrichFilterMode, EnrichItem, EnrichOptions, FetchedMetadata,
};
use tagger::{
    batch_clean_filenames, batch_square_crop_covers, inspect_library, save_single_tag,
    LibraryEntry,
};
use youtube::{fetch_single_or_playlist_smart, FetchEngine, PlaylistResult, PlaylistTrack};
use ytdlp::EngineStatus;

// ===== Sistema de Tokens (Obsidian Studio / Paper Sleeve) =====
#[derive(Clone, Copy)]
struct ThemePalette {
    is_dark: bool,
    bg_canvas: Color32,
    bg_rail: Color32,
    bg_surface: Color32,
    bg_surface_alt: Color32,
    bg_input: Color32,
    border: Color32,
    text_primary: Color32,
    text_secondary: Color32,
    text_muted: Color32,
    brand: Color32,
    on_brand: Color32,
    info: Color32,
    warn: Color32,
    danger: Color32,
    row_stripe: Color32,
    nav_active_bg: Color32,
}

const DARK_PALETTE: ThemePalette = ThemePalette {
    is_dark: true,
    bg_canvas: Color32::from_rgb(14, 16, 21),
    bg_rail: Color32::from_rgb(19, 22, 29),
    bg_surface: Color32::from_rgb(23, 27, 36),
    bg_surface_alt: Color32::from_rgb(31, 36, 48),
    bg_input: Color32::from_rgb(17, 20, 27),
    border: Color32::from_rgb(38, 44, 59),
    text_primary: Color32::from_rgb(238, 241, 246),
    text_secondary: Color32::from_rgb(184, 193, 207),
    text_muted: Color32::from_rgb(138, 148, 166),
    brand: Color32::from_rgb(34, 197, 94),
    on_brand: Color32::from_rgb(6, 26, 13),
    info: Color32::from_rgb(96, 165, 250),
    warn: Color32::from_rgb(245, 158, 11),
    danger: Color32::from_rgb(244, 63, 94),
    row_stripe: Color32::from_rgb(19, 22, 30),
    nav_active_bg: Color32::from_rgb(26, 36, 32),
};

const LIGHT_PALETTE: ThemePalette = ThemePalette {
    is_dark: false,
    bg_canvas: Color32::from_rgb(246, 247, 249),
    bg_rail: Color32::from_rgb(236, 239, 243),
    bg_surface: Color32::from_rgb(255, 255, 255),
    bg_surface_alt: Color32::from_rgb(240, 243, 247),
    bg_input: Color32::from_rgb(255, 255, 255),
    border: Color32::from_rgb(216, 222, 232),
    text_primary: Color32::from_rgb(18, 22, 31),
    text_secondary: Color32::from_rgb(59, 68, 84),
    text_muted: Color32::from_rgb(100, 111, 128),
    brand: Color32::from_rgb(21, 128, 61),
    on_brand: Color32::from_rgb(255, 255, 255),
    info: Color32::from_rgb(29, 78, 216),
    warn: Color32::from_rgb(180, 83, 9),
    danger: Color32::from_rgb(190, 18, 60),
    row_stripe: Color32::from_rgb(248, 249, 251),
    nav_active_bg: Color32::from_rgb(220, 242, 228),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Download,
    Organize,
    Metadata,
    Health,
    Library,
}

impl ActiveTab {
    fn title(self) -> &'static str {
        match self {
            ActiveTab::Download => "Baixar do YouTube",
            ActiveTab::Organize => "Organizar Datas",
            ActiveTab::Metadata => "Preencher Metadados",
            ActiveTab::Health => "Verificar Saúde",
            ActiveTab::Library => "Editor & Capas",
        }
    }

    fn nav_label(self) -> &'static str {
        self.title()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MatchFilter {
    All,
    MatchedOnly,
    UnmatchedOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HealthFilter {
    All,
    Corrupted,
    Warning,
    Duplicates,
    Ok,
}

struct FetchPayload {
    playlist: PlaylistResult,
    files: Vec<LocalAudioFile>,
    engine: FetchEngine,
}

struct DlLoadPayload {
    playlist: PlaylistResult,
    engine: FetchEngine,
    existing: Vec<bool>,
}

pub(crate) struct DownloadRowItem {
    pub track: PlaylistTrack,
    pub selected: bool,
    pub already_exists: bool,
    pub state: TrackDownloadState,
}

enum BgMessage {
    EngineChecked(EngineStatus),
    EngineUpdated(Result<EngineStatus, String>),
    OrganizeLoaded(Result<FetchPayload, String>),
    OrganizeRecomputed(u64, AnalysisResult),
    OrganizeApplied {
        rows: Vec<matcher::MatchRow>,
        adj: usize,
        ign: usize,
        err: usize,
    },
    DlLoaded(Result<DlLoadPayload, String>),
    LibraryLoaded(Result<Vec<LibraryEntry>, String>),
    LibraryBatchDone {
        message: String,
        is_err: bool,
        reload: bool,
    },
    HealthActionDone {
        message: String,
        is_err: bool,
    },
    MetaManualFetched {
        idx: usize,
        result: Option<FetchedMetadata>,
    },
}

struct CliConfig {
    demo: bool,
    initial_tab: ActiveTab,
    dark_mode: bool,
}

impl CliConfig {
    fn from_args() -> Self {
        let mut cfg = Self {
            demo: false,
            initial_tab: ActiveTab::Download,
            dark_mode: true,
        };
        let args: Vec<String> = std::env::args().collect();
        let mut i = 1;
        while i < args.len() {
            match args[i].as_str() {
                "--demo" => cfg.demo = true,
                "--tab" if i + 1 < args.len() => {
                    cfg.initial_tab = match args[i + 1].to_lowercase().as_str() {
                        "download" | "baixar" => ActiveTab::Download,
                        "organize" | "organizar" => ActiveTab::Organize,
                        "metadata" | "metadados" => ActiveTab::Metadata,
                        "health" | "saude" => ActiveTab::Health,
                        "library" | "editor" => ActiveTab::Library,
                        _ => ActiveTab::Download,
                    };
                    i += 1;
                }
                "--theme" if i + 1 < args.len() => {
                    cfg.dark_mode = !matches!(args[i + 1].to_lowercase().as_str(), "light" | "claro");
                    i += 1;
                }
                _ => {}
            }
            i += 1;
        }
        cfg
    }
}

struct AppState {
    demo_mode: bool,
    dark_mode: bool,
    tab: ActiveTab,
    status_msg: Option<(bool, String)>,

    // Texturas cacheadas (ícone do app e prévia de capa 1:1)
    brand_icon_tex: Option<egui::TextureHandle>,
    cover_preview_key: Option<String>,
    cover_preview_tex: Option<egui::TextureHandle>,

    bg_tx: mpsc::Sender<BgMessage>,
    bg_rx: Receiver<BgMessage>,

    engine_status: EngineStatus,
    is_updating_engine: bool,

    // ===== ABA 1: BAIXAR =====
    dl_url: String,
    dl_folder: String,
    dl_quality: AudioQuality,
    dl_pattern: FilenamePattern,
    dl_crop_square: bool,
    dl_clean_tags: bool,
    dl_auto_organize: bool,
    dl_skip_existing: bool,
    dl_album_override: String,
    dl_force_ytdlp: bool,
    dl_search: String,

    dl_is_loading: bool,
    dl_playlist_title: String,
    dl_engine_used: Option<FetchEngine>,
    dl_items: Vec<DownloadRowItem>,

    dl_is_downloading: bool,
    dl_engine_banner: Option<(f32, String)>,
    dl_rx: Option<Receiver<DownloadEvent>>,
    dl_cancel: Arc<AtomicBool>,
    dl_queue_map: Vec<usize>,

    // ===== ABA 2: ORGANIZAR =====
    org_url: String,
    org_folder: String,
    org_cutoff: f64,
    org_spacing: SpacingMode,
    org_reverse: bool,
    org_force_ytdlp: bool,
    org_filter: MatchFilter,
    org_search: String,
    org_is_loading: bool,
    org_is_applying: bool,
    org_playlist: Option<PlaylistResult>,
    org_files: Option<Vec<LocalAudioFile>>,
    org_engine: Option<FetchEngine>,
    org_analysis: Option<AnalysisResult>,
    org_recompute_seq: u64,
    org_recompute_due: Option<Instant>,

    // ===== ABA 3: METADADOS =====
    meta_folder: String,
    meta_filter: EnrichFilterMode,
    meta_embed_cover: bool,
    meta_overwrite: bool,
    meta_rename_clean: bool,
    meta_search: String,
    meta_scanning: bool,
    meta_applying: bool,
    meta_manual_searching: bool,
    meta_progress: (usize, usize, String),
    meta_rx: Option<Receiver<EnrichEvent>>,
    meta_cancel: Arc<AtomicBool>,
    meta_items: Vec<EnrichItem>,
    meta_selected_idx: Option<usize>,
    meta_edit_title: String,
    meta_edit_artist: String,
    meta_edit_album: String,
    meta_edit_year: String,
    meta_edit_genre: String,
    meta_edit_track: String,
    meta_manual_query: String,

    // ===== ABA 4: SAÚDE =====
    health_folder: String,
    health_mode: ScanMode,
    health_recursive: bool,
    health_filter: HealthFilter,
    health_search: String,
    health_scanning: bool,
    health_progress: (usize, usize),
    health_rx: Option<Receiver<HealthEvent>>,
    health_cancel: Arc<AtomicBool>,
    health_report: Option<AudioHealthReport>,
    health_confirm_delete: bool,

    // ===== ABA 5: EDITOR & CAPAS =====
    lib_folder: String,
    lib_search: String,
    lib_loading: bool,
    lib_entries: Vec<LibraryEntry>,
    lib_selected: Option<usize>,
    edit_title: String,
    edit_artist: String,
    edit_album: String,
    edit_track: String,
    edit_cover_path: Option<PathBuf>,
}

impl AppState {
    fn new(ctx: &egui::Context, cli: CliConfig) -> Self {
        let (bg_tx, bg_rx) = mpsc::channel();
        let default_music = if cli.demo {
            "C:\\Musicas\\Playlist Noite".to_string()
        } else {
            dirs::audio_dir()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        };

        let brand_icon_tex = load_brand_icon_texture(ctx);

        let mut state = Self {
            demo_mode: cli.demo,
            dark_mode: cli.dark_mode,
            tab: cli.initial_tab,
            status_msg: None,
            brand_icon_tex,
            cover_preview_key: None,
            cover_preview_tex: None,

            bg_tx,
            bg_rx,
            engine_status: EngineStatus::default(),
            is_updating_engine: !cli.demo,

            dl_url: String::new(),
            dl_folder: default_music.clone(),
            dl_quality: AudioQuality::Kbps320,
            dl_pattern: FilenamePattern::ArtistTitle,
            dl_crop_square: true,
            dl_clean_tags: true,
            dl_auto_organize: true,
            dl_skip_existing: true,
            dl_album_override: String::new(),
            dl_force_ytdlp: false,
            dl_search: String::new(),
            dl_is_loading: false,
            dl_playlist_title: String::new(),
            dl_engine_used: None,
            dl_items: Vec::new(),
            dl_is_downloading: false,
            dl_engine_banner: None,
            dl_rx: None,
            dl_cancel: Arc::new(AtomicBool::new(false)),
            dl_queue_map: Vec::new(),

            org_url: String::new(),
            org_folder: default_music.clone(),
            org_cutoff: 0.60,
            org_spacing: SpacingMode::Days,
            org_reverse: false,
            org_force_ytdlp: false,
            org_filter: MatchFilter::All,
            org_search: String::new(),
            org_is_loading: false,
            org_is_applying: false,
            org_playlist: None,
            org_files: None,
            org_engine: None,
            org_analysis: None,
            org_recompute_seq: 0,
            org_recompute_due: None,

            meta_folder: default_music.clone(),
            meta_filter: EnrichFilterMode::MissingMetadataOrCover,
            meta_embed_cover: true,
            meta_overwrite: false,
            meta_rename_clean: false,
            meta_search: String::new(),
            meta_scanning: false,
            meta_applying: false,
            meta_manual_searching: false,
            meta_progress: (0, 0, String::new()),
            meta_rx: None,
            meta_cancel: Arc::new(AtomicBool::new(false)),
            meta_items: Vec::new(),
            meta_selected_idx: None,
            meta_edit_title: String::new(),
            meta_edit_artist: String::new(),
            meta_edit_album: String::new(),
            meta_edit_year: String::new(),
            meta_edit_genre: String::new(),
            meta_edit_track: String::new(),
            meta_manual_query: String::new(),

            health_folder: default_music.clone(),
            health_mode: ScanMode::Fast,
            health_recursive: false,
            health_filter: HealthFilter::All,
            health_search: String::new(),
            health_scanning: false,
            health_progress: (0, 0),
            health_rx: None,
            health_cancel: Arc::new(AtomicBool::new(false)),
            health_report: None,
            health_confirm_delete: false,

            lib_folder: default_music,
            lib_search: String::new(),
            lib_loading: false,
            lib_entries: Vec::new(),
            lib_selected: None,
            edit_title: String::new(),
            edit_artist: String::new(),
            edit_album: String::new(),
            edit_track: String::new(),
            edit_cover_path: None,
        };

        if cli.demo {
            state.populate_demo_state();
        } else {
            let tx = state.bg_tx.clone();
            thread::spawn(move || {
                let status = ytdlp::ensure_or_update_ytdlp(false)
                    .unwrap_or_else(|_| ytdlp::get_status_blocking());
                let _ = tx.send(BgMessage::EngineChecked(status));
            });
        }

        state
    }

    fn populate_demo_state(&mut self) {
        self.engine_status = demo::demo_engine_status();
        self.dl_url = "https://music.youtube.com/playlist?list=PL_exemplo_noite".into();
        self.dl_playlist_title = "Playlist Noite (exemplo)".into();
        self.dl_engine_used = Some(FetchEngine::Native);
        self.dl_items = demo::demo_download_items();
        self.dl_queue_map = (0..self.dl_items.len()).collect();

        let (pl, analysis, eng) = demo::demo_organize_result();
        self.org_url = "https://music.youtube.com/playlist?list=PL_exemplo_noite".into();
        self.org_playlist = Some(pl);
        self.org_analysis = Some(analysis);
        self.org_engine = Some(eng);

        self.meta_items = demo::demo_metadata_items();
        self.select_meta_item(0);

        self.health_report = Some(demo::demo_health_report());

        self.lib_entries = demo::demo_library_entries();
        self.select_lib_entry(0);

        self.status_msg = Some((false, "Dados ilustrativos carregados (modo de demonstração)".into()));
    }

    fn palette(&self) -> ThemePalette {
        if self.dark_mode {
            DARK_PALETTE
        } else {
            LIGHT_PALETTE
        }
    }

    fn has_active_bg_work(&self) -> bool {
        !self.demo_mode
            && (self.is_updating_engine
                || self.dl_is_loading
                || self.dl_is_downloading
                || self.org_is_loading
                || self.org_is_applying
                || self.org_recompute_due.is_some()
                || self.meta_scanning
                || self.meta_applying
                || self.meta_manual_searching
                || self.health_scanning
                || self.lib_loading)
    }

    fn ensure_cover_preview(&mut self, ctx: &egui::Context, key: String, seed: u8, path: Option<&PathBuf>) {
        if self.cover_preview_key.as_deref() == Some(key.as_str()) {
            return;
        }
        self.cover_preview_key = Some(key.clone());
        if self.demo_mode {
            self.cover_preview_tex = Some(demo::generate_demo_cover_texture(ctx, &key, seed));
            return;
        }
        self.cover_preview_tex = path.and_then(|p| load_mp3_cover_texture(ctx, p, &key));
    }

    fn start_engine_update(&mut self, force: bool) {
        if self.demo_mode || self.is_updating_engine {
            return;
        }
        self.is_updating_engine = true;
        if force {
            self.status_msg = Some((false, "Atualizando motor yt-dlp...".into()));
        }
        let tx = self.bg_tx.clone();
        thread::spawn(move || {
            let res = ytdlp::ensure_or_update_ytdlp(force);
            let _ = tx.send(BgMessage::EngineUpdated(res));
        });
    }

    fn start_dl_load(&mut self) {
        if self.demo_mode {
            return;
        }
        let url = self.dl_url.trim().to_string();
        if url.is_empty() {
            self.status_msg = Some((true, "Cole um link de playlist ou música do YouTube.".into()));
            return;
        }
        let folder = PathBuf::from(self.dl_folder.trim());
        let force = self.dl_force_ytdlp;
        let tx = self.bg_tx.clone();
        self.dl_is_loading = true;
        self.status_msg = Some((false, "Buscando músicas no YouTube...".into()));

        thread::spawn(move || {
            let res = (|| -> Result<DlLoadPayload, String> {
                let (playlist, engine) = fetch_single_or_playlist_smart(&url, force)?;
                let existing = if folder.is_dir() {
                    find_existing_indices(&playlist.tracks, &folder, 0.72)
                } else {
                    vec![false; playlist.tracks.len()]
                };
                Ok(DlLoadPayload {
                    playlist,
                    engine,
                    existing,
                })
            })();
            let _ = tx.send(BgMessage::DlLoaded(res));
        });
    }

    fn start_dl_queue(&mut self) {
        if self.demo_mode {
            return;
        }
        let folder = self.dl_folder.trim().to_string();
        if folder.is_empty() {
            self.status_msg = Some((true, "Escolha uma pasta de destino para salvar os MP3s.".into()));
            return;
        }
        let mut selected_tracks = Vec::new();
        let mut queue_map = Vec::new();
        for (i, item) in self.dl_items.iter_mut().enumerate() {
            if item.selected {
                item.state = TrackDownloadState::Queued;
                selected_tracks.push(item.track.clone());
                queue_map.push(i);
            }
        }
        if selected_tracks.is_empty() {
            self.status_msg = Some((true, "Selecione pelo menos uma música para baixar.".into()));
            return;
        }
        let album_override = {
            let t = self.dl_album_override.trim();
            if t.is_empty() { None } else { Some(t.to_string()) }
        };
        let opts = DownloadOptions {
            dest_folder: PathBuf::from(folder),
            quality: self.dl_quality,
            filename_pattern: self.dl_pattern,
            crop_cover_square: self.dl_crop_square,
            clean_titles_and_tags: self.dl_clean_tags,
            auto_organize_dates: self.dl_auto_organize,
            skip_existing: self.dl_skip_existing,
            album_override,
            total_playlist_tracks: self.dl_items.len(),
        };
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.dl_rx = Some(rx);
        self.dl_cancel = cancel.clone();
        self.dl_queue_map = queue_map;
        self.dl_is_downloading = true;
        self.dl_engine_banner = None;
        self.status_msg = Some((false, format!("Baixando {} música(s)...", selected_tracks.len())));
        thread::spawn(move || {
            run_download_queue(selected_tracks, opts, tx, cancel);
        });
    }

    fn start_org_analysis(&mut self) {
        if self.demo_mode {
            return;
        }
        let url = self.org_url.trim().to_string();
        let folder = self.org_folder.trim().to_string();
        if url.is_empty() {
            self.status_msg = Some((true, "Cole o link da playlist do YouTube ou YT Music.".into()));
            return;
        }
        let path = PathBuf::from(&folder);
        if folder.is_empty() || !path.is_dir() {
            self.status_msg = Some((true, "Selecione uma pasta de músicas válida.".into()));
            return;
        }
        let force = self.org_force_ytdlp;
        let tx = self.bg_tx.clone();
        self.org_is_loading = true;
        self.status_msg = Some((false, "Buscando playlist e analisando pasta...".into()));
        thread::spawn(move || {
            let res = (|| -> Result<FetchPayload, String> {
                let (playlist, engine) = fetch_single_or_playlist_smart(&url, force)?;
                let files = scan_audio_folder(&path)?;
                Ok(FetchPayload { playlist, files, engine })
            })();
            let _ = tx.send(BgMessage::OrganizeLoaded(res));
        });
    }

    fn schedule_org_recompute(&mut self, immediate: bool) {
        if self.demo_mode || self.org_playlist.is_none() || self.org_files.is_none() {
            return;
        }
        if immediate {
            self.org_recompute_due = None;
            self.spawn_org_recompute();
        } else {
            self.org_recompute_due = Some(Instant::now() + Duration::from_millis(150));
        }
    }

    fn spawn_org_recompute(&mut self) {
        let (Some(pl), Some(files)) = (self.org_playlist.as_ref(), self.org_files.as_ref()) else {
            return;
        };
        self.org_recompute_seq += 1;
        let seq = self.org_recompute_seq;
        let tracks = pl.tracks.clone();
        let files_c = files.clone();
        let cutoff = self.org_cutoff;
        let spacing = self.org_spacing;
        let reverse = self.org_reverse;
        let tx = self.bg_tx.clone();
        thread::spawn(move || {
            let res = analyze_matches(&tracks, &files_c, cutoff, spacing, reverse);
            let _ = tx.send(BgMessage::OrganizeRecomputed(seq, res));
        });
    }

    fn start_org_apply(&mut self) {
        if self.demo_mode {
            return;
        }
        let Some(ref analysis) = self.org_analysis else {
            return;
        };
        let mut rows = analysis.rows.clone();
        let tx = self.bg_tx.clone();
        self.org_is_applying = true;
        self.status_msg = Some((false, "Sincronizando datas de modificação...".into()));
        thread::spawn(move || {
            let (adj, ign, err) = apply_timestamps(&mut rows);
            let _ = tx.send(BgMessage::OrganizeApplied { rows, adj, ign, err });
        });
    }

    fn start_meta_scan(&mut self) {
        if self.demo_mode {
            return;
        }
        let folder = PathBuf::from(self.meta_folder.trim());
        if !folder.is_dir() {
            self.status_msg = Some((true, "Selecione uma pasta válida para buscar metadados.".into()));
            return;
        }
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.meta_rx = Some(rx);
        self.meta_cancel = cancel.clone();
        self.meta_scanning = true;
        self.meta_selected_idx = None;
        self.meta_progress = (0, 0, String::new());
        self.status_msg = Some((false, "Buscando metadados online (iTunes e Deezer)...".into()));
        let mode = self.meta_filter;
        thread::spawn(move || {
            scan_and_fetch_metadata(folder, mode, tx, cancel);
        });
    }

    fn start_meta_apply(&mut self) {
        if self.demo_mode {
            return;
        }
        let to_apply: Vec<(usize, PathBuf, FetchedMetadata)> = self
            .meta_items
            .iter()
            .enumerate()
            .filter_map(|(i, it)| {
                if it.selected {
                    it.found.clone().map(|f| (i, it.path.clone(), f))
                } else {
                    None
                }
            })
            .collect();
        if to_apply.is_empty() {
            self.status_msg = Some((true, "Selecione pelo menos uma música com metadados encontrados.".into()));
            return;
        }
        let opts = EnrichOptions {
            overwrite_existing: self.meta_overwrite,
            embed_cover_art: self.meta_embed_cover,
            rename_file_clean: self.meta_rename_clean,
        };
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.meta_rx = Some(rx);
        self.meta_cancel = cancel.clone();
        self.meta_applying = true;
        self.meta_progress = (0, to_apply.len(), "Gravando ID3v2.3...".into());
        self.status_msg = Some((false, format!("Aplicando metadados em {} música(s)...", to_apply.len())));
        thread::spawn(move || {
            apply_enriched_metadata(to_apply, opts, tx, cancel);
        });
    }

    fn select_meta_item(&mut self, idx: usize) {
        if let Some(it) = self.meta_items.get(idx) {
            self.meta_selected_idx = Some(idx);
            if let Some(ref f) = it.found {
                self.meta_edit_title = f.title.clone();
                self.meta_edit_artist = f.artist.clone();
                self.meta_edit_album = f.album.clone();
                self.meta_edit_year = f.year.map(|y| y.to_string()).unwrap_or_default();
                self.meta_edit_genre = f.genre.clone().unwrap_or_default();
                self.meta_edit_track = f.track.map(|t| t.to_string()).unwrap_or_default();
                self.meta_manual_query = format!("{} {}", f.artist, f.title).trim().to_string();
            } else {
                self.meta_edit_title = it.current.title.clone();
                self.meta_edit_artist = it.current.artist.clone();
                self.meta_edit_album = it.current.album.clone();
                self.meta_edit_year = it.current.year.map(|y| y.to_string()).unwrap_or_default();
                self.meta_edit_genre = it.current.genre.clone();
                self.meta_edit_track = it.current.track.map(|t| t.to_string()).unwrap_or_default();
                self.meta_manual_query = it
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string();
            }
        }
    }

    fn start_health_scan(&mut self) {
        if self.demo_mode {
            return;
        }
        let folder = PathBuf::from(self.health_folder.trim());
        if !folder.is_dir() {
            self.status_msg = Some((true, "Selecione uma pasta válida para verificar.".into()));
            return;
        }
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.health_rx = Some(rx);
        self.health_cancel = cancel.clone();
        self.health_scanning = true;
        self.health_progress = (0, 0);
        self.health_confirm_delete = false;
        self.status_msg = Some((false, "Verificando integridade dos arquivos...".into()));
        let mode = self.health_mode;
        let rec = self.health_recursive;
        thread::spawn(move || {
            scan_folder_health(folder, mode, rec, tx, cancel);
        });
    }

    fn start_library_load(&mut self) {
        if self.demo_mode {
            return;
        }
        let folder = PathBuf::from(self.lib_folder.trim());
        if !folder.is_dir() {
            self.status_msg = Some((true, "Selecione uma pasta válida para carregar.".into()));
            return;
        }
        self.lib_loading = true;
        self.lib_selected = None;
        let tx = self.bg_tx.clone();
        thread::spawn(move || {
            let res = inspect_library(&folder);
            let _ = tx.send(BgMessage::LibraryLoaded(res));
        });
    }

    fn select_lib_entry(&mut self, idx: usize) {
        if let Some(e) = self.lib_entries.get(idx) {
            self.lib_selected = Some(idx);
            self.edit_title = e.title.clone();
            self.edit_artist = e.artist.clone();
            self.edit_album = e.album.clone();
            self.edit_track = e.track.map(|n| n.to_string()).unwrap_or_default();
            self.edit_cover_path = None;
        }
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        if self.demo_mode {
            return;
        }

        if let Some(due) = self.org_recompute_due {
            if Instant::now() >= due {
                self.org_recompute_due = None;
                self.spawn_org_recompute();
            } else {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }

        while let Ok(msg) = self.bg_rx.try_recv() {
            match msg {
                BgMessage::EngineChecked(status) => {
                    self.is_updating_engine = false;
                    self.engine_status = status;
                }
                BgMessage::EngineUpdated(res) => {
                    self.is_updating_engine = false;
                    match res {
                        Ok(status) => {
                            let ver = status.ytdlp_version.clone().unwrap_or_else(|| "pronto".into());
                            self.engine_status = status;
                            self.status_msg = Some((false, format!("yt-dlp atualizado ({}).", ver)));
                        }
                        Err(e) => {
                            self.status_msg = Some((true, format!("Erro ao atualizar yt-dlp: {}", e)));
                        }
                    }
                }
                BgMessage::DlLoaded(res) => {
                    self.dl_is_loading = false;
                    match res {
                        Ok(payload) => {
                            self.dl_playlist_title = payload.playlist.playlist_title;
                            self.dl_engine_used = Some(payload.engine);
                            let total = payload.playlist.tracks.len();
                            let existing_count = payload.existing.iter().filter(|&&x| x).count();
                            self.dl_items = payload
                                .playlist
                                .tracks
                                .into_iter()
                                .enumerate()
                                .map(|(i, track)| {
                                    let exists = payload.existing.get(i).copied().unwrap_or(false);
                                    DownloadRowItem {
                                        track,
                                        selected: !exists,
                                        already_exists: exists,
                                        state: TrackDownloadState::Queued,
                                    }
                                })
                                .collect();
                            self.status_msg = Some((
                                false,
                                if existing_count > 0 && existing_count < total {
                                    format!("{} faixa(s) carregadas ({} já na pasta; só faltantes marcadas).", total, existing_count)
                                } else {
                                    format!("{} faixa(s) carregadas via {}.", total, payload.engine.label())
                                },
                            ));
                        }
                        Err(e) => self.status_msg = Some((true, e)),
                    }
                }
                BgMessage::OrganizeLoaded(res) => {
                    self.org_is_loading = false;
                    match res {
                        Ok(payload) => {
                            self.org_engine = Some(payload.engine);
                            self.org_playlist = Some(payload.playlist);
                            self.org_files = Some(payload.files);
                            self.schedule_org_recompute(true);
                        }
                        Err(e) => self.status_msg = Some((true, e)),
                    }
                }
                BgMessage::OrganizeRecomputed(seq, analysis) => {
                    if seq == self.org_recompute_seq {
                        self.status_msg = Some((
                            false,
                            format!("{}/{} músicas correspondidas.", analysis.summary.matched_count, analysis.summary.total_yt),
                        ));
                        self.org_analysis = Some(analysis);
                    }
                }
                BgMessage::OrganizeApplied { rows, adj, ign, err } => {
                    self.org_is_applying = false;
                    if let Some(ref mut a) = self.org_analysis {
                        a.rows = rows;
                    }
                    self.status_msg = Some((
                        err > 0,
                        if err == 0 {
                            format!("Datas sincronizadas: {} ajustadas, {} ignoradas.", adj, ign)
                        } else {
                            format!("{} ajustadas, {} ignoradas, {} erros.", adj, ign, err)
                        },
                    ));
                }
                BgMessage::LibraryLoaded(res) => {
                    self.lib_loading = false;
                    match res {
                        Ok(entries) => {
                            let count = entries.len();
                            self.lib_entries = entries;
                            self.status_msg = Some((false, format!("{} MP3 carregados.", count)));
                        }
                        Err(e) => self.status_msg = Some((true, e)),
                    }
                }
                BgMessage::LibraryBatchDone { message, is_err, reload } => {
                    self.status_msg = Some((is_err, message));
                    if reload {
                        self.cover_preview_key = None;
                        self.start_library_load();
                    }
                }
                BgMessage::HealthActionDone { message, is_err } => {
                    self.status_msg = Some((is_err, message));
                }
                BgMessage::MetaManualFetched { idx, result } => {
                    self.meta_manual_searching = false;
                    if let Some(meta) = result {
                        if let Some(item) = self.meta_items.get_mut(idx) {
                            item.found = Some(meta);
                            item.selected = true;
                        }
                        self.select_meta_item(idx);
                        self.status_msg = Some((false, "Metadados atualizados pela busca manual.".into()));
                    } else {
                        self.status_msg = Some((true, "Nenhum resultado encontrado para essa busca.".into()));
                    }
                }
            }
        }

        let mut dl_finished = false;
        if let Some(ref rx) = self.dl_rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    DownloadEvent::EngineStatus { message, progress } => {
                        self.dl_engine_banner = Some((progress, message));
                    }
                    DownloadEvent::TrackState { track_idx, state } => {
                        if let Some(&item_idx) = self.dl_queue_map.get(track_idx) {
                            if let Some(item) = self.dl_items.get_mut(item_idx) {
                                item.state = state;
                            }
                        }
                    }
                    DownloadEvent::Finished { done, skipped, failed, cancelled } => {
                        dl_finished = true;
                        let prefix = if cancelled { "Cancelado:" } else { "Fila concluída:" };
                        self.status_msg = Some((
                            failed > 0,
                            format!("{} {} baixadas, {} puladas, {} falhas.", prefix, done, skipped, failed),
                        ));
                    }
                    DownloadEvent::FatalError(err) => {
                        dl_finished = true;
                        self.status_msg = Some((true, err));
                    }
                }
            }
        }
        if dl_finished {
            self.dl_is_downloading = false;
            self.dl_rx = None;
            self.dl_engine_banner = None;
            let tx = self.bg_tx.clone();
            thread::spawn(move || {
                let _ = tx.send(BgMessage::EngineChecked(ytdlp::get_status_blocking()));
            });
        }

        let mut meta_finished = false;
        if let Some(ref rx) = self.meta_rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    EnrichEvent::Progress { done, total, current_file } => {
                        self.meta_progress = (done, total, current_file);
                    }
                    EnrichEvent::Finished(items) => {
                        meta_finished = true;
                        let count = items.len();
                        let found_online = items
                            .iter()
                            .filter(|it| it.found.as_ref().map(|f| f.source != "Arquivo").unwrap_or(false))
                            .count();
                        self.meta_items = items;
                        self.status_msg = Some((
                            false,
                            if count == 0 {
                                "Nenhum MP3 sem metadados nessa pasta.".into()
                            } else {
                                format!("{} analisados, {} encontrados online (iTunes/Deezer).", count, found_online)
                            },
                        ));
                    }
                    EnrichEvent::ApplyProgress { done, total } => {
                        self.meta_progress = (done, total, "Gravando ID3v2.3...".into());
                    }
                    EnrichEvent::ApplyDone { updated, skipped, errors, results } => {
                        meta_finished = true;
                        for (idx, res) in results {
                            if let Some(item) = self.meta_items.get_mut(idx) {
                                match res {
                                    Ok(maybe_new_path) => {
                                        if let Some(new_p) = maybe_new_path {
                                            if let Some(n) = new_p.file_name().and_then(|x| x.to_str()) {
                                                item.file_name = n.to_string();
                                            }
                                            item.path = new_p;
                                        }
                                        item.apply_status = Some(Ok(()));
                                        item.selected = false;
                                    }
                                    Err(e) => item.apply_status = Some(Err(e)),
                                }
                            }
                        }
                        self.status_msg = Some((
                            errors > 0,
                            format!("ID3v2.3 salvo: {} atualizadas, {} puladas, {} erros.", updated, skipped, errors),
                        ));
                    }
                    EnrichEvent::Error(e) => {
                        meta_finished = true;
                        self.status_msg = Some((true, e));
                    }
                }
            }
        }
        if meta_finished {
            self.meta_scanning = false;
            self.meta_applying = false;
            self.meta_rx = None;
        }

        let mut health_finished = false;
        if let Some(ref rx) = self.health_rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    HealthEvent::Progress { done, total } => self.health_progress = (done, total),
                    HealthEvent::Done(report) => {
                        health_finished = true;
                        self.status_msg = Some((
                            report.corrupted_count > 0,
                            format!(
                                "{} arquivos verificados: {} corrompidos, {} avisos, {} duplicados.",
                                report.total, report.corrupted_count, report.warning_count, report.duplicate_count
                            ),
                        ));
                        self.health_report = Some(report);
                    }
                    HealthEvent::Error(e) => {
                        health_finished = true;
                        self.status_msg = Some((true, e));
                    }
                }
            }
        }
        if health_finished {
            self.health_scanning = false;
            self.health_rx = None;
        }

        if self.has_active_bg_work() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }
}

// ===== Tema e helpers visuais =====
fn apply_theme(ctx: &egui::Context, p: ThemePalette) {
    let mut visuals = if p.is_dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    visuals.window_fill = p.bg_canvas;
    visuals.panel_fill = p.bg_canvas;
    visuals.extreme_bg_color = p.bg_input;
    visuals.faint_bg_color = p.row_stripe;
    visuals.override_text_color = Some(p.text_primary);

    visuals.widgets.noninteractive.bg_fill = p.bg_surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.noninteractive.rounding = Rounding::same(6.0_f32);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);

    visuals.widgets.inactive.bg_fill = p.bg_surface_alt;
    visuals.widgets.inactive.bg_stroke = Stroke::new(
        1.0_f32,
        if p.is_dark {
            Color32::from_rgb(74, 84, 106)
        } else {
            Color32::from_rgb(164, 174, 189)
        },
    );
    visuals.widgets.inactive.rounding = Rounding::same(6.0_f32);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);

    visuals.widgets.hovered.bg_fill = p.bg_surface_alt;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.text_muted);
    visuals.widgets.hovered.rounding = Rounding::same(6.0_f32);

    visuals.widgets.active.bg_fill = p.nav_active_bg;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.brand);
    visuals.widgets.active.rounding = Rounding::same(6.0_f32);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(p.brand.r(), p.brand.g(), p.brand.b(), 42);
    visuals.selection.stroke = Stroke::new(1.0_f32, p.brand);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.interact_size.y = 24.0;
    style.spacing.slider_rail_height = 4.0;
    style.spacing.window_margin = Margin::same(0.0_f32);
    ctx.set_style(style);
}

fn surface_panel(p: ThemePalette) -> egui::Frame {
    egui::Frame::none()
        .fill(p.bg_surface)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(Rounding::same(8.0_f32))
        .inner_margin(Margin::same(12.0_f32))
}

fn primary_btn(text: impl Into<String>, p: ThemePalette, min_w: f32) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into()).strong().color(p.on_brand))
        .fill(p.brand)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(6.0_f32))
        .min_size(Vec2::new(min_w, 30.0))
}

fn secondary_btn(text: impl Into<String>, p: ThemePalette, min_w: f32) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into()).color(p.text_primary))
        .fill(p.bg_surface_alt)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(Rounding::same(6.0_f32))
        .min_size(Vec2::new(min_w, 30.0))
}

fn status_tag(ui: &mut egui::Ui, text: &str, color: Color32) {
    let is_light_bg = ui.visuals().dark_mode == false;
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), if is_light_bg { 26 } else { 36 });
    let fg = if is_light_bg {
        color
    } else {
        Color32::from_rgb(
            ((color.r() as u16 * 2 + 255) / 3) as u8,
            ((color.g() as u16 * 2 + 255) / 3) as u8,
            ((color.b() as u16 * 2 + 255) / 3) as u8,
        )
    };
    egui::Frame::none()
        .fill(bg)
        .rounding(Rounding::same(4.0_f32))
        .inner_margin(Margin::symmetric(7.0_f32, 2.0_f32))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).strong().color(fg));
        });
}

fn summary_metric(ui: &mut egui::Ui, value: impl ToString, label: &str, color: Color32, p: ThemePalette) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(RichText::new(value.to_string()).monospace().strong().size(13.0).color(color));
        ui.label(RichText::new(label).size(12.0).color(p.text_muted));
    });
}

fn load_brand_icon_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let bytes = include_bytes!("../assets/icon.png");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture("mp3tool_brand_icon", color_img, egui::TextureOptions::LINEAR))
}

fn load_mp3_cover_texture(ctx: &egui::Context, path: &PathBuf, key: &str) -> Option<egui::TextureHandle> {
    let tag = id3::Tag::read_from_path(path).ok()?;
    let pic = tag.pictures().next()?;
    let img = image::load_from_memory(&pic.data).ok()?.resize(160, 160, image::imageops::FilterType::Triangle).into_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture(key, color_img, egui::TextureOptions::LINEAR))
}

fn cover_preview_box(ui: &mut egui::Ui, tex: Option<&egui::TextureHandle>, caption: &str, p: ThemePalette) {
    let side = 82.0;
    ui.vertical(|ui| {
        if let Some(t) = tex {
            let img = egui::Image::new(t).fit_to_exact_size(Vec2::splat(side)).rounding(Rounding::same(6.0_f32));
            ui.add(img);
        } else {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
            ui.painter().rect(rect, Rounding::same(6.0_f32), p.bg_surface_alt, Stroke::new(1.0_f32, p.border));
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "Sem capa", egui::FontId::proportional(11.0), p.text_muted);
        }
        ui.label(RichText::new(caption).size(10.5).color(p.text_muted));
    });
}

// ===== Renderização das 5 abas + sidebar + status bar =====
impl AppState {
    fn render_sidebar(&mut self, ctx: &egui::Context, p: ThemePalette) {
        egui::SidePanel::left("sidebar")
            .exact_width(210.0)
            .resizable(false)
            .frame(egui::Frame::none().fill(p.bg_rail).inner_margin(Margin::symmetric(12.0_f32, 16.0_f32)))
            .show(ctx, |ui| {
                // Marca real (ícone + nome, sem badge estático nem subtítulo)
                ui.horizontal(|ui| {
                    if let Some(ref tex) = self.brand_icon_tex {
                        ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(26.0)).rounding(Rounding::same(6.0_f32)));
                    }
                    ui.label(RichText::new("MP3 Tool").size(17.0).strong().color(p.text_primary));
                });

                ui.add_space(18.0);

                // As 5 ferramentas em navegação lateral limpa
                let tabs = [
                    ActiveTab::Download,
                    ActiveTab::Organize,
                    ActiveTab::Metadata,
                    ActiveTab::Health,
                    ActiveTab::Library,
                ];
                for t in tabs {
                    let selected = self.tab == t;
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
                    let fill = if selected {
                        p.nav_active_bg
                    } else if resp.hovered() {
                        p.bg_surface_alt
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter().rect_filled(rect, Rounding::same(6.0_f32), fill);
                    if selected {
                        let bar = egui::Rect::from_min_size(
                            egui::pos2(rect.left() + 1.0, rect.top() + 7.0),
                            Vec2::new(3.0, rect.height() - 14.0),
                        );
                        ui.painter().rect_filled(bar, Rounding::same(2.0_f32), p.brand);
                    }
                    let txt_color = if selected { p.text_primary } else { p.text_secondary };
                    let weight = if selected {
                        egui::FontId::new(13.0, egui::FontFamily::Proportional)
                    } else {
                        egui::FontId::proportional(13.0)
                    };
                    ui.painter().text(
                        egui::pos2(rect.left() + 14.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        t.nav_label(),
                        weight,
                        txt_color,
                    );
                    if resp.clicked() {
                        self.tab = t;
                    }
                }

                // Rodapé discreto da barra lateral
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    let theme_lbl = if self.dark_mode { "Usar tema claro" } else { "Usar tema escuro" };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(theme_lbl).size(12.0).color(p.text_secondary))
                                .fill(p.bg_surface)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .min_size(Vec2::new(ui.available_width(), 28.0)),
                        )
                        .clicked()
                    {
                        self.dark_mode = !self.dark_mode;
                        apply_theme(ctx, self.palette());
                    }

                    ui.add_space(6.0);
                    if ui
                        .add_enabled(
                            !self.is_updating_engine,
                            egui::Button::new(RichText::new("Atualizar yt-dlp").size(12.0).color(p.text_secondary))
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .min_size(Vec2::new(ui.available_width(), 28.0)),
                        )
                        .clicked()
                    {
                        self.start_engine_update(true);
                    }

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let ff_txt = if self.engine_status.ffmpeg_installed { "pronto" } else { "auto" };
                        let ff_col = if self.engine_status.ffmpeg_installed { p.brand } else { p.warn };
                        ui.label(RichText::new("FFmpeg").size(11.5).color(p.text_muted));
                        ui.label(RichText::new(ff_txt).size(11.5).color(ff_col));
                    });
                    ui.horizontal(|ui| {
                        let yt_txt = if self.is_updating_engine {
                            "verificando..."
                        } else if let Some(ref v) = self.engine_status.ytdlp_version {
                            v.as_str()
                        } else {
                            "nativo"
                        };
                        let yt_col = if self.engine_status.ytdlp_version.is_some() { p.brand } else { p.info };
                        ui.label(RichText::new("yt-dlp").size(11.5).color(p.text_muted));
                        ui.label(RichText::new(yt_txt).monospace().size(11.0).color(yt_col));
                    });
                    ui.separator();
                });
            });
    }

    fn render_status_bar(&self, ctx: &egui::Context, p: ThemePalette) {
        egui::TopBottomPanel::bottom("status_bar")
            .exact_height(32.0)
            .frame(
                egui::Frame::none()
                    .fill(p.bg_rail)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .inner_margin(Margin::symmetric(16.0_f32, 7.0_f32)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some((is_err, ref msg)) = self.status_msg {
                        let color = if is_err { p.danger } else { p.text_secondary };
                        let prefix = if is_err { "Erro: " } else { "" };
                        ui.label(RichText::new(format!("{}{}", prefix, msg)).size(11.5).color(color));
                    } else {
                        ui.label(RichText::new("Pronto").size(11.5).color(p.text_muted));
                    }
                });
            });
    }

    fn render_section_header(&self, ui: &mut egui::Ui, p: ThemePalette, right_hint: Option<&str>) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.tab.title()).size(20.0).strong().color(p.text_primary));
            if let Some(hint) = right_hint {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(hint).size(12.0).color(p.text_muted));
                });
            }
        });
        ui.add_space(8.0);
    }

    // ================= ABA 1: BAIXAR =================
    fn render_download_tab(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        self.render_section_header(ui, p, Some("MP3 com capa 1:1 e tags ID3v2.3"));

        surface_panel(p).show(ui, |ui| {
            let label_w = 104.0;
            let btn_w = 132.0;
            let input_w = (ui.available_width() - label_w - btn_w - 18.0).max(200.0);

            ui.horizontal(|ui| {
                ui.add_sized([label_w, 30.0], egui::Label::new(RichText::new("Link YouTube").color(p.text_secondary)));
                let resp = ui.add_sized(
                    [input_w, 28.0],
                    egui::TextEdit::singleline(&mut self.dl_url)
                        .vertical_align(Align::Center)
                        .margin(Margin::symmetric(8.0_f32, 5.0_f32))
                        .hint_text("Playlist (?list=...) ou vídeo (watch?v=...)"),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.start_dl_load();
                }
                if ui
                    .add_enabled(!self.dl_is_loading && !self.dl_is_downloading, secondary_btn("Carregar faixas", p, btn_w))
                    .clicked()
                {
                    self.start_dl_load();
                }
            });

            ui.horizontal(|ui| {
                ui.add_sized([label_w, 30.0], egui::Label::new(RichText::new("Pasta destino").color(p.text_secondary)));
                ui.add_sized(
                    [input_w, 28.0],
                    egui::TextEdit::singleline(&mut self.dl_folder)
                        .vertical_align(Align::Center)
                        .margin(Margin::symmetric(8.0_f32, 5.0_f32))
                        .hint_text("Pasta onde os MP3s serão salvos"),
                );
                if ui.add(secondary_btn("Escolher pasta", p, btn_w)).clicked() {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        self.dl_folder = folder.display().to_string();
                    }
                }
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Qualidade").size(12.0).color(p.text_muted));
                egui::ComboBox::from_id_salt("dl_quality")
                    .selected_text(self.dl_quality.label())
                    .show_ui(ui, |ui| {
                        for q in [AudioQuality::Kbps320, AudioQuality::Kbps256, AudioQuality::Kbps192, AudioQuality::Kbps128] {
                            ui.selectable_value(&mut self.dl_quality, q, q.label());
                        }
                    });
                ui.label(RichText::new("Nome").size(12.0).color(p.text_muted));
                egui::ComboBox::from_id_salt("dl_pattern")
                    .selected_text(self.dl_pattern.label())
                    .show_ui(ui, |ui| {
                        for pat in [FilenamePattern::ArtistTitle, FilenamePattern::TitleOnly, FilenamePattern::NumberArtistTitle] {
                            ui.selectable_value(&mut self.dl_pattern, pat, pat.label());
                        }
                    });
                ui.checkbox(&mut self.dl_crop_square, "Capa 1:1");
                ui.checkbox(&mut self.dl_clean_tags, "ID3v2.3");
                ui.checkbox(&mut self.dl_auto_organize, "Auto-ordenar datas");
                ui.checkbox(&mut self.dl_skip_existing, "Pular existentes");
            });

            if let Some((prog, ref msg)) = self.dl_engine_banner {
                ui.add(egui::ProgressBar::new(prog).text(msg.clone()));
            }
        });

        ui.add_space(10.0);

        if !self.dl_items.is_empty() {
            let selected_count = self.dl_items.iter().filter(|i| i.selected).count();
            let done_count = self.dl_items.iter().filter(|i| matches!(i.state, TrackDownloadState::Done(_))).count();
            let existing_count = self.dl_items.iter().filter(|i| i.already_exists).count();

            // Faixa de resumo compacta + ação principal única
            ui.horizontal(|ui| {
                ui.label(RichText::new(&self.dl_playlist_title).strong().color(p.text_primary));
                ui.add_space(8.0);
                summary_metric(ui, self.dl_items.len(), "faixas", p.text_primary, p);
                summary_metric(ui, selected_count, "selecionadas", p.brand, p);
                if existing_count > 0 {
                    summary_metric(ui, existing_count, "na pasta", p.warn, p);
                }
                if done_count > 0 {
                    summary_metric(ui, done_count, "concluídas", p.brand, p);
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.dl_is_downloading {
                        if ui.add(egui::Button::new(RichText::new("Cancelar").strong().color(Color32::WHITE)).fill(p.danger).min_size(Vec2::new(110.0, 30.0))).clicked() {
                            self.dl_cancel.store(true, Ordering::Relaxed);
                        }
                    } else if ui
                        .add_enabled(selected_count > 0, primary_btn(format!("Baixar ({})", selected_count), p, 132.0))
                        .clicked()
                    {
                        self.start_dl_queue();
                    }
                });
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.small_button("Todas").clicked() {
                    for it in &mut self.dl_items { it.selected = true; }
                }
                if ui.small_button("Só faltantes").clicked() {
                    for it in &mut self.dl_items { it.selected = !it.already_exists; }
                }
                if ui.small_button("Nenhuma").clicked() {
                    for it in &mut self.dl_items { it.selected = false; }
                }
                ui.add_sized([200.0, 24.0], egui::TextEdit::singleline(&mut self.dl_search).hint_text("Filtrar por nome..."));
            });

            ui.add_space(6.0);
            let q = self.dl_search.trim().to_lowercase();
            let visible: Vec<usize> = self
                .dl_items
                .iter()
                .enumerate()
                .filter(|(_, it)| q.is_empty() || it.track.title.to_lowercase().contains(&q) || it.track.artist.to_lowercase().contains(&q))
                .map(|(i, _)| i)
                .collect();

            surface_panel(p).show(ui, |ui| {
                TableBuilder::new(ui)
                    .striped(true)
                    .resizable(true)
                    .cell_layout(Layout::left_to_right(Align::Center))
                    .column(Column::exact(30.0))
                    .column(Column::exact(36.0))
                    .column(Column::remainder().at_least(240.0))
                    .column(Column::exact(150.0))
                    .column(Column::exact(58.0))
                    .column(Column::exact(132.0))
                    .header(26.0, |mut h| {
                        h.col(|ui| { ui.label(RichText::new("Sel").size(12.0).color(p.text_muted)); });
                        h.col(|ui| { ui.label(RichText::new("#").size(12.0).color(p.text_muted)); });
                        h.col(|ui| { ui.label(RichText::new("Música").size(12.0).color(p.text_muted)); });
                        h.col(|ui| { ui.label(RichText::new("Artista").size(12.0).color(p.text_muted)); });
                        h.col(|ui| { ui.label(RichText::new("Tempo").size(12.0).color(p.text_muted)); });
                        h.col(|ui| { ui.label(RichText::new("Status").size(12.0).color(p.text_muted)); });
                    })
                    .body(|body| {
                        body.rows(30.0, visible.len(), |mut row| {
                            let idx = visible[row.index()];
                            let item = &mut self.dl_items[idx];
                            row.col(|ui| { ui.checkbox(&mut item.selected, ""); });
                            row.col(|ui| {
                                ui.label(RichText::new(format!("{:02}", item.track.index)).monospace().color(p.text_muted));
                            });
                            row.col(|ui| {
                                let clean = item.track.title.clone();
                                ui.label(RichText::new(&clean).color(p.text_primary)).on_hover_text(&clean);
                                if item.already_exists {
                                    status_tag(ui, "na pasta", p.warn);
                                }
                            });
                            row.col(|ui| { ui.label(RichText::new(&item.track.artist).color(p.text_secondary)); });
                            row.col(|ui| { ui.label(RichText::new(item.track.duration_label()).monospace().color(p.text_muted)); });
                            row.col(|ui| match &item.state {
                                TrackDownloadState::Queued => { ui.label(RichText::new("Aguardando").size(11.5).color(p.text_muted)); }
                                TrackDownloadState::Downloading(prog) => {
                                    ui.add(egui::ProgressBar::new(*prog).desired_width(120.0).text(format!("{:.0}%", prog * 100.0)));
                                }
                                TrackDownloadState::Converting => status_tag(ui, "Convertendo", p.info),
                                TrackDownloadState::Tagging => status_tag(ui, "Capa e ID3", p.info),
                                TrackDownloadState::Done(path) => {
                                    status_tag(ui, "Concluído", p.brand);
                                    ui.label("").on_hover_text(path.display().to_string());
                                }
                                TrackDownloadState::Skipped(why) => status_tag(ui, why, p.warn),
                                TrackDownloadState::Failed(err) => {
                                    status_tag(ui, "Erro", p.danger);
                                    ui.label("").on_hover_text(err);
                                }
                            });
                        });
                    });
            });
        } else if !self.dl_is_loading {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Cole um link de playlist ou música do YouTube e pressione Enter.").color(p.text_muted));
            });
        }
    }

    // ================= ABA 2: ORGANIZAR DATAS =================
    fn render_organize_tab(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        self.render_section_header(ui, p, Some("Sincroniza data de modificação com a ordem da playlist"));

        surface_panel(p).show(ui, |ui| {
            let label_w = 104.0;
            let btn_w = 132.0;
            let input_w = (ui.available_width() - label_w - btn_w - 18.0).max(200.0);

            ui.horizontal(|ui| {
                ui.add_sized([label_w, 30.0], egui::Label::new(RichText::new("Link YouTube").color(p.text_secondary)));
                let resp = ui.add_sized(
                    [input_w, 28.0],
                    egui::TextEdit::singleline(&mut self.org_url)
                        .vertical_align(Align::Center)
                        .margin(Margin::symmetric(8.0_f32, 5.0_f32))
                        .hint_text("https://www.youtube.com/playlist?list=..."),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.start_org_analysis();
                }
                if ui.add_enabled(!self.org_is_loading, secondary_btn("Analisar pasta", p, btn_w)).clicked() {
                    self.start_org_analysis();
                }
            });

            ui.horizontal(|ui| {
                ui.add_sized([label_w, 30.0], egui::Label::new(RichText::new("Pasta local").color(p.text_secondary)));
                ui.add_sized(
                    [input_w, 28.0],
                    egui::TextEdit::singleline(&mut self.org_folder)
                        .vertical_align(Align::Center)
                        .margin(Margin::symmetric(8.0_f32, 5.0_f32)),
                );
                if ui.add(secondary_btn("Escolher pasta", p, btn_w)).clicked() {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        self.org_folder = folder.display().to_string();
                    }
                }
            });

            ui.add_space(4.0);
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Sensibilidade").size(12.0).color(p.text_muted));
                changed |= ui.add(egui::Slider::new(&mut self.org_cutoff, 0.40..=0.90).step_by(0.05).fixed_decimals(2)).changed();
                ui.label(RichText::new("Intervalo").size(12.0).color(p.text_muted));
                egui::ComboBox::from_id_salt("org_spacing")
                    .selected_text(match self.org_spacing {
                        SpacingMode::Days => "Dias",
                        SpacingMode::Hours => "Horas",
                        SpacingMode::Seconds => "5 segundos",
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui.selectable_value(&mut self.org_spacing, SpacingMode::Days, "Dias").changed();
                        changed |= ui.selectable_value(&mut self.org_spacing, SpacingMode::Hours, "Horas").changed();
                        changed |= ui.selectable_value(&mut self.org_spacing, SpacingMode::Seconds, "5 segundos").changed();
                    });
                changed |= ui.checkbox(&mut self.org_reverse, "Inverter ordem").changed();
                ui.checkbox(&mut self.org_force_ytdlp, "Usar yt-dlp direto");
            });
            if changed {
                self.schedule_org_recompute(false);
            }
        });

        ui.add_space(10.0);

        let mut trigger_org_apply = false;
        if let Some(ref analysis) = self.org_analysis {
            let s = &analysis.summary;
            let pl_title = self.org_playlist.as_ref().map(|x| x.playlist_title.as_str()).unwrap_or("");

            ui.horizontal(|ui| {
                ui.label(RichText::new(pl_title).strong().color(p.text_primary));
                ui.add_space(8.0);
                summary_metric(ui, s.total_yt, "no YouTube", p.text_primary, p);
                summary_metric(ui, s.total_files, "na pasta", p.info, p);
                summary_metric(ui, s.matched_count, "correspondidas", p.brand, p);
                if s.unmatched_count > 0 {
                    summary_metric(ui, s.unmatched_count, "faltam", p.warn, p);
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let can_sync = !self.org_is_loading && !self.org_is_applying && s.matched_count > 0;
                    if ui.add_enabled(can_sync, primary_btn("Sincronizar datas", p, 148.0)).clicked() {
                        trigger_org_apply = true;
                    }
                });
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.org_filter, MatchFilter::All, "Todas");
                ui.selectable_value(&mut self.org_filter, MatchFilter::MatchedOnly, "Encontradas");
                ui.selectable_value(&mut self.org_filter, MatchFilter::UnmatchedOnly, "Não encontradas");
                ui.add_sized([200.0, 24.0], egui::TextEdit::singleline(&mut self.org_search).hint_text("Filtrar..."));
            });

            ui.add_space(6.0);
            let q = self.org_search.trim().to_lowercase();
            let filtered: Vec<&matcher::MatchRow> = analysis
                .rows
                .iter()
                .filter(|r| match self.org_filter {
                    MatchFilter::All => true,
                    MatchFilter::MatchedOnly => r.matched_file.is_some(),
                    MatchFilter::UnmatchedOnly => r.matched_file.is_none(),
                })
                .filter(|r| {
                    q.is_empty()
                        || r.yt_title.to_lowercase().contains(&q)
                        || r.matched_file.as_ref().map(|f| f.file_name.to_lowercase().contains(&q)).unwrap_or(false)
                })
                .collect();

            surface_panel(p).show(ui, |ui| {
                TableBuilder::new(ui)
                    .striped(true)
                    .resizable(true)
                    .cell_layout(Layout::left_to_right(Align::Center))
                    .column(Column::exact(36.0))
                    .column(Column::remainder().at_least(190.0))
                    .column(Column::remainder().at_least(190.0))
                    .column(Column::exact(64.0))
                    .column(Column::exact(122.0))
                    .column(Column::exact(88.0))
                    .header(26.0, |mut h| {
                        h.col(|ui| { ui.label(RichText::new("#").size(12.0).color(p.text_muted)); });
                        h.col(|ui| { ui.label(RichText::new("Faixa no YouTube").size(12.0).color(p.text_muted)); });
                        h.col(|ui| { ui.label(RichText::new("Arquivo local").size(12.0).color(p.text_muted)); });
                        h.col(|ui| { ui.label(RichText::new("Match").size(12.0).color(p.text_muted)); });
                        h.col(|ui| { ui.label(RichText::new("Nova data").size(12.0).color(p.text_muted)); });
                        h.col(|ui| { ui.label(RichText::new("Status").size(12.0).color(p.text_muted)); });
                    })
                    .body(|body| {
                        body.rows(27.0, filtered.len(), |mut row| {
                            let r = filtered[row.index()];
                            row.col(|ui| { ui.label(RichText::new(format!("{:02}", r.playlist_index)).monospace().color(p.text_muted)); });
                            row.col(|ui| { ui.label(RichText::new(&r.yt_title).color(p.text_primary)).on_hover_text(&r.yt_title); });
                            row.col(|ui| {
                                if let Some(ref f) = r.matched_file {
                                    ui.label(RichText::new(&f.file_name).color(p.text_secondary)).on_hover_text(f.path.display().to_string());
                                } else {
                                    ui.label(RichText::new("não encontrado").color(p.danger));
                                }
                            });
                            row.col(|ui| {
                                if r.matched_file.is_some() {
                                    let pct = r.score * 100.0;
                                    let c = if pct >= 85.0 { p.brand } else if pct >= 70.0 { p.info } else { p.warn };
                                    ui.label(RichText::new(format!("{:.0}%", pct)).monospace().strong().color(c));
                                } else {
                                    ui.label(RichText::new("-").color(p.text_muted));
                                }
                            });
                            row.col(|ui| {
                                if let Some(dt) = r.planned_date {
                                    ui.label(RichText::new(dt.format("%d/%m/%Y %H:%M").to_string()).monospace().size(11.5).color(p.text_muted));
                                } else {
                                    ui.label(RichText::new("-").color(p.text_muted));
                                }
                            });
                            row.col(|ui| match &r.apply_status {
                                Some(Ok(())) => status_tag(ui, "Aplicado", p.brand),
                                Some(Err(e)) => {
                                    status_tag(ui, "Erro", p.danger);
                                    ui.label("").on_hover_text(e);
                                }
                                None => {
                                    if r.matched_file.is_some() {
                                        status_tag(ui, "Pronto", p.info);
                                    } else {
                                        status_tag(ui, "Falta", p.warn);
                                    }
                                }
                            });
                        });
                    });
            });
        }
        if trigger_org_apply {
            self.start_org_apply();
        }
    }

    // ================= ABA 3: PREENCHER METADADOS =================
    fn render_metadata_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, p: ThemePalette) {
        self.render_section_header(ui, p, Some("Busca no iTunes e Deezer, preserva data de modificação"));

        surface_panel(p).show(ui, |ui| {
            let label_w = 104.0;
            let btn_w = 136.0;
            let input_w = (ui.available_width() - label_w - btn_w - 18.0).max(200.0);

            ui.horizontal(|ui| {
                ui.add_sized([label_w, 30.0], egui::Label::new(RichText::new("Pasta de MP3").color(p.text_secondary)));
                ui.add_sized(
                    [input_w, 28.0],
                    egui::TextEdit::singleline(&mut self.meta_folder)
                        .vertical_align(Align::Center)
                        .margin(Margin::symmetric(8.0_f32, 5.0_f32)),
                );
                if ui.add_enabled(!self.meta_scanning && !self.meta_applying, secondary_btn("Buscar metadados", p, btn_w)).clicked() {
                    self.start_meta_scan();
                }
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Filtro").size(12.0).color(p.text_muted));
                egui::ComboBox::from_id_salt("meta_filter_combo")
                    .selected_text(self.meta_filter.label())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.meta_filter, EnrichFilterMode::MissingMetadataOrCover, EnrichFilterMode::MissingMetadataOrCover.label());
                        ui.selectable_value(&mut self.meta_filter, EnrichFilterMode::AllMp3s, EnrichFilterMode::AllMp3s.label());
                    });
                ui.checkbox(&mut self.meta_embed_cover, "Baixar capa 1:1");
                ui.checkbox(&mut self.meta_overwrite, "Sobrescrever tags existentes");
                ui.checkbox(&mut self.meta_rename_clean, "Renomear p/ Artista - Título");
            });

            if self.meta_scanning || self.meta_applying {
                let (done, total, ref name) = self.meta_progress;
                let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
                ui.add(egui::ProgressBar::new(frac).text(format!("{}/{} - {}", done, total, name)));
            }
        });

        ui.add_space(10.0);

        if !self.meta_items.is_empty() {
            let sel_count = self.meta_items.iter().filter(|i| i.selected && i.found.is_some()).count();
            let online_count = self.meta_items.iter().filter(|i| i.found.as_ref().map(|f| f.source != "Arquivo").unwrap_or(false)).count();

            ui.horizontal(|ui| {
                summary_metric(ui, self.meta_items.len(), "arquivos", p.text_primary, p);
                summary_metric(ui, online_count, "encontrados online", p.brand, p);
                summary_metric(ui, sel_count, "selecionados", p.info, p);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let busy = self.meta_scanning || self.meta_applying;
                    if busy {
                        if ui.add(egui::Button::new(RichText::new("Cancelar").strong().color(Color32::WHITE)).fill(p.danger)).clicked() {
                            self.meta_cancel.store(true, Ordering::Relaxed);
                        }
                    } else if ui.add_enabled(sel_count > 0, primary_btn(format!("Aplicar ({})", sel_count), p, 132.0)).clicked() {
                        self.start_meta_apply();
                    }
                });
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.small_button("Todas").clicked() {
                    for it in &mut self.meta_items { if it.found.is_some() { it.selected = true; } }
                }
                if ui.small_button("Confiança >= 70%").clicked() {
                    for it in &mut self.meta_items {
                        it.selected = it.found.as_ref().map(|f| f.confidence >= 0.70 && f.source != "Arquivo").unwrap_or(false);
                    }
                }
                if ui.small_button("Nenhuma").clicked() {
                    for it in &mut self.meta_items { it.selected = false; }
                }
                ui.add_sized([200.0, 24.0], egui::TextEdit::singleline(&mut self.meta_search).hint_text("Filtrar..."));
            });

            ui.add_space(6.0);
            let q = self.meta_search.trim().to_lowercase();
            let visible: Vec<usize> = self
                .meta_items
                .iter()
                .enumerate()
                .filter(|(_, it)| {
                    q.is_empty()
                        || it.file_name.to_lowercase().contains(&q)
                        || it.found.as_ref().map(|f| f.title.to_lowercase().contains(&q) || f.artist.to_lowercase().contains(&q)).unwrap_or(false)
                })
                .map(|(i, _)| i)
                .collect();

            // Prepara prévia de capa para a faixa selecionada antes de entrar nas colunas
            if let Some(sel_idx) = self.meta_selected_idx {
                if let Some(item) = self.meta_items.get(sel_idx) {
                    let has_preview = item.found.as_ref().and_then(|f| f.cover_url.as_ref()).is_some();
                    if has_preview {
                        let key = format!("meta_cover_{}", sel_idx);
                        let path_opt = if self.demo_mode { None } else { Some(item.path.clone()) };
                        self.ensure_cover_preview(ctx, key, sel_idx as u8, path_opt.as_ref());
                    } else {
                        self.cover_preview_key = None;
                        self.cover_preview_tex = None;
                    }
                }
            }

            let total_w = ui.available_width();
            let gap = 12.0;
            let right_w = 320.0_f32.min(total_w * 0.40).max(270.0);
            let left_w = (total_w - right_w - gap - 6.0).max(320.0);
            let panel_h = ui.available_height().max(320.0);

            let mut clicked_row = None;
            ui.allocate_ui_with_layout(Vec2::new(total_w, panel_h), Layout::left_to_right(Align::TOP), |ui| {
                // Lista à esquerda em container vertical isolado
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    ui.set_max_width(left_w);
                    ui.set_min_height(panel_h);
                    surface_panel(p).show(ui, |ui| {
                        ui.set_width(left_w - 26.0);
                        ui.set_max_width(left_w - 26.0);
                        ui.set_min_height(panel_h - 26.0);
                        // Cabeçalho alinhado manualmente + ScrollArea vertical
                        ui.horizontal(|ui| {
                            ui.add_sized([28.0, 22.0], egui::Label::new(RichText::new("Sel").size(11.5).color(p.text_muted)));
                            ui.add_sized([(left_w - 196.0).max(160.0), 22.0], egui::Label::new(RichText::new("Arquivo e resultado").size(11.5).color(p.text_muted)));
                            ui.add_sized([82.0, 22.0], egui::Label::new(RichText::new("Fonte").size(11.5).color(p.text_muted)));
                            ui.add_sized([54.0, 22.0], egui::Label::new(RichText::new("Ação").size(11.5).color(p.text_muted)));
                        });
                        ui.separator();
                        egui::ScrollArea::vertical().id_salt("meta_list_scroll").show(ui, |ui| {
                            for (row_i, &idx) in visible.iter().enumerate() {
                                let it = &mut self.meta_items[idx];
                                let is_sel = self.meta_selected_idx == Some(idx);
                                let bg = if is_sel {
                                    p.nav_active_bg
                                } else if row_i % 2 == 1 {
                                    p.row_stripe
                                } else {
                                    Color32::TRANSPARENT
                                };
                                egui::Frame::none()
                                    .fill(bg)
                                    .rounding(Rounding::same(5.0_f32))
                                    .inner_margin(Margin::symmetric(4.0_f32, 6.0_f32))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.add_sized([24.0, 28.0], egui::Checkbox::without_text(&mut it.selected));
                                            ui.vertical(|ui| {
                                                ui.set_width((left_w - 208.0).max(150.0));
                                                ui.spacing_mut().item_spacing.y = 1.0;
                                                let c = if is_sel { p.brand } else { p.text_primary };
                                                ui.add(egui::Label::new(RichText::new(&it.file_name).size(12.0).strong().color(c)).truncate());
                                                if let Some(ref f) = it.found {
                                                    let yr = f.year.map(|y| format!(" ({})", y)).unwrap_or_default();
                                                    let sub = if f.album.is_empty() {
                                                        format!("{} - {}{}", f.artist, f.title, yr)
                                                    } else {
                                                        format!("{} - {} / {}{}", f.artist, f.title, f.album, yr)
                                                    };
                                                    ui.add(egui::Label::new(RichText::new(sub).size(11.0).color(p.text_secondary)).truncate());
                                                }
                                            });
                                            ui.allocate_ui_with_layout(Vec2::new(82.0, 26.0), Layout::left_to_right(Align::Center), |ui| {
                                                ui.set_min_width(82.0);
                                                match (&it.apply_status, &it.found) {
                                                    (Some(Ok(())), _) => status_tag(ui, "Salvo", p.brand),
                                                    (Some(Err(e)), _) => { status_tag(ui, "Erro", p.danger); ui.label("").on_hover_text(e); }
                                                    (None, Some(f)) => {
                                                        let c = if f.confidence >= 0.80 && f.source != "Arquivo" {
                                                            p.brand
                                                        } else if f.confidence >= 0.65 && f.source != "Arquivo" {
                                                            p.info
                                                        } else {
                                                            p.warn
                                                        };
                                                        status_tag(ui, &format!("{} {:.0}%", f.source, f.confidence * 100.0), c);
                                                    }
                                                    (None, None) => status_tag(ui, "N/D", p.text_muted),
                                                }
                                            });
                                            if ui.add_sized([54.0, 24.0], egui::Button::new(RichText::new("Revisar").size(11.0))).clicked() {
                                                clicked_row = Some(idx);
                                            }
                                        });
                                    });
                            }
                        });
                    });
                });

                ui.add_space(gap);

                // Painel de revisão à direita com prévia real 1:1
                ui.vertical(|ui| {
                    ui.set_width(right_w);
                    ui.set_max_width(right_w);
                    ui.set_min_height(panel_h);
                    surface_panel(p).show(ui, |ui| {
                        let inner_w = (right_w - 28.0).max(200.0);
                        ui.set_width(inner_w);
                        ui.set_max_width(inner_w);
                        ui.set_min_height(panel_h - 26.0);
                        ui.label(RichText::new("Revisar faixa selecionada").strong().size(14.5).color(p.text_primary));
                        ui.add_space(6.0);

                        if let Some(idx) = self.meta_selected_idx {
                            if let Some(item) = self.meta_items.get(idx).cloned() {
                                ui.horizontal_top(|ui| {
                                    let cap = if item.found.as_ref().and_then(|f| f.cover_url.as_ref()).is_some() {
                                        "Capa 1:1 (600x600)"
                                    } else {
                                        "Sem capa"
                                    };
                                    cover_preview_box(ui, self.cover_preview_tex.as_ref(), cap, p);
                                    let side_col_w = (inner_w - 102.0).max(120.0);
                                    ui.vertical(|ui| {
                                        ui.set_width(side_col_w);
                                        ui.set_max_width(side_col_w);
                                        ui.add(egui::Label::new(RichText::new(&item.file_name).size(11.5).color(p.text_primary)).truncate());
                                        ui.label(RichText::new(item.current.summary_badge()).size(11.0).color(p.warn));
                                        ui.add_space(6.0);
                                        ui.label(RichText::new("Busca manual").size(11.0).color(p.text_muted));
                                        ui.add_sized([side_col_w, 24.0], egui::TextEdit::singleline(&mut self.meta_manual_query).vertical_align(Align::Center));
                                        if ui.add_enabled(!self.meta_manual_searching, secondary_btn("Buscar novamente", p, side_col_w)).clicked() && !self.demo_mode {
                                            let q = self.meta_manual_query.clone();
                                            let tx = self.bg_tx.clone();
                                            self.meta_manual_searching = true;
                                            thread::spawn(move || {
                                                let result = search_metadata_for_query(&q);
                                                let _ = tx.send(BgMessage::MetaManualFetched { idx, result });
                                            });
                                        }
                                    });
                                });

                                ui.spacing_mut().item_spacing.y = 4.0;
                                ui.add_space(4.0);
                                ui.separator();
                                ui.add_space(2.0);

                                ui.label(RichText::new("Título").size(11.0).color(p.text_muted));
                                ui.add_sized([ui.available_width(), 24.0], egui::TextEdit::singleline(&mut self.meta_edit_title));
                                ui.label(RichText::new("Artista").size(11.0).color(p.text_muted));
                                ui.add_sized([ui.available_width(), 24.0], egui::TextEdit::singleline(&mut self.meta_edit_artist));
                                ui.label(RichText::new("Álbum").size(11.0).color(p.text_muted));
                                ui.add_sized([ui.available_width(), 24.0], egui::TextEdit::singleline(&mut self.meta_edit_album));

                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new("Ano").size(11.0).color(p.text_muted));
                                        ui.add_sized([68.0, 24.0], egui::TextEdit::singleline(&mut self.meta_edit_year));
                                    });
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new("Faixa").size(11.0).color(p.text_muted));
                                        ui.add_sized([52.0, 24.0], egui::TextEdit::singleline(&mut self.meta_edit_track));
                                    });
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new("Gênero").size(11.0).color(p.text_muted));
                                        ui.add_sized([ui.available_width().max(80.0), 24.0], egui::TextEdit::singleline(&mut self.meta_edit_genre));
                                    });
                                });

                                ui.add_space(8.0);
                                if ui.add(secondary_btn("Salvar edição na lista", p, 170.0)).clicked() {
                                    if let Some(it) = self.meta_items.get_mut(idx) {
                                        let prev_cover = it.found.as_ref().and_then(|f| f.cover_url.clone());
                                        let prev_total = it.found.as_ref().and_then(|f| f.total_tracks);
                                        it.found = Some(FetchedMetadata {
                                            title: self.meta_edit_title.trim().to_string(),
                                            artist: self.meta_edit_artist.trim().to_string(),
                                            album: self.meta_edit_album.trim().to_string(),
                                            year: self.meta_edit_year.trim().parse::<i32>().ok(),
                                            genre: {
                                                let g = self.meta_edit_genre.trim();
                                                if g.is_empty() { None } else { Some(g.to_string()) }
                                            },
                                            track: self.meta_edit_track.trim().parse::<u32>().ok(),
                                            total_tracks: prev_total,
                                            cover_url: prev_cover,
                                            source: "Editado".into(),
                                            confidence: 1.0,
                                        });
                                        it.selected = true;
                                    }
                                    self.status_msg = Some((false, "Edição aplicada na fila. Clique em Aplicar para gravar no arquivo.".into()));
                                }
                            }
                        } else {
                            ui.label(RichText::new("Clique em Revisar em uma faixa para conferir e editar os campos.").color(p.text_muted));
                        }
                    });
                });
            });
            if let Some(idx) = clicked_row {
                self.select_meta_item(idx);
            }
        }
    }

    // ================= ABA 4: VERIFICAR SAÚDE =================
    fn render_health_tab(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        self.render_section_header(ui, p, Some("Detecta arquivos corrompidos, truncados, sem capa e duplicados"));

        surface_panel(p).show(ui, |ui| {
            let label_w = 104.0;
            let btn_w = 132.0;
            let input_w = (ui.available_width() - label_w - btn_w - 18.0).max(200.0);

            ui.horizontal(|ui| {
                ui.add_sized([label_w, 30.0], egui::Label::new(RichText::new("Pasta de áudio").color(p.text_secondary)));
                ui.add_sized([input_w, 30.0], egui::TextEdit::singleline(&mut self.health_folder));
                if ui.add(secondary_btn("Escolher pasta", p, btn_w)).clicked() {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        self.health_folder = folder.display().to_string();
                    }
                }
            });

            ui.horizontal(|ui| {
                ui.label(RichText::new("Modo").size(12.0).color(p.text_muted));
                egui::ComboBox::from_id_salt("health_mode")
                    .selected_text(self.health_mode.label())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.health_mode, ScanMode::Fast, ScanMode::Fast.label());
                        ui.selectable_value(&mut self.health_mode, ScanMode::Deep, ScanMode::Deep.label());
                    });
                ui.checkbox(&mut self.health_recursive, "Incluir subpastas");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.health_scanning {
                        if ui.add(egui::Button::new(RichText::new("Cancelar").strong().color(Color32::WHITE)).fill(p.danger)).clicked() {
                            self.health_cancel.store(true, Ordering::Relaxed);
                        }
                    } else if ui.add(primary_btn("Escanear pasta", p, 136.0)).clicked() {
                        self.start_health_scan();
                    }
                });
            });

            if self.health_scanning {
                let (done, total) = self.health_progress;
                let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
                ui.add(egui::ProgressBar::new(frac).text(format!("{}/{} verificados", done, total)));
            }
        });

        ui.add_space(10.0);

        if let Some(ref mut report) = self.health_report {
            ui.horizontal_wrapped(|ui| {
                summary_metric(ui, report.total, "total", p.text_primary, p);
                summary_metric(ui, report.ok_count, "íntegros", p.brand, p);
                summary_metric(ui, report.warning_count, "avisos", p.warn, p);
                summary_metric(ui, report.corrupted_count, "corrompidos", p.danger, p);
                summary_metric(ui, report.duplicate_count, "duplicados", p.info, p);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let corrupted_paths: Vec<PathBuf> = report.entries.iter().filter(|e| e.status == HealthStatus::Corrupted).map(|e| e.path.clone()).collect();
                    let selected_paths: Vec<PathBuf> = report.entries.iter().filter(|e| e.selected).map(|e| e.path.clone()).collect();

                    if ui.add(secondary_btn("Exportar .txt", p, 108.0)).clicked() && !self.demo_mode {
                        if let Some(save_path) = rfd::FileDialog::new().set_file_name("relatorio_saude_mp3.txt").save_file() {
                            match export_report_txt(report, &save_path) {
                                Ok(()) => self.status_msg = Some((false, format!("Relatório salvo em {}", save_path.display()))),
                                Err(e) => self.status_msg = Some((true, e)),
                            }
                        }
                    }

                    if !self.health_confirm_delete {
                        if ui.add_enabled(!selected_paths.is_empty(), secondary_btn(format!("Excluir ({})", selected_paths.len()), p, 100.0)).clicked() {
                            self.health_confirm_delete = true;
                        }
                    } else {
                        if ui.button("Cancelar").clicked() { self.health_confirm_delete = false; }
                        if ui.add(egui::Button::new(RichText::new("Confirmar exclusão").strong().color(Color32::WHITE)).fill(p.danger)).clicked() && !self.demo_mode {
                            let tx = self.bg_tx.clone();
                            let to_del = selected_paths.clone();
                            thread::spawn(move || {
                                let (d, e) = delete_files(&to_del);
                                let _ = tx.send(BgMessage::HealthActionDone { message: format!("{} excluídos ({} erros).", d, e), is_err: e > 0 });
                            });
                            report.entries.retain(|e| !e.selected);
                            report.total = report.entries.len();
                            self.health_confirm_delete = false;
                        }
                    }

                    if ui.add_enabled(!corrupted_paths.is_empty(), secondary_btn(format!("Quarentena ({})", corrupted_paths.len()), p, 120.0)).clicked() && !self.demo_mode {
                        let base = report.folder.clone();
                        let tx = self.bg_tx.clone();
                        thread::spawn(move || {
                            let (m, e) = quarantine_files(&corrupted_paths, &base);
                            let _ = tx.send(BgMessage::HealthActionDone { message: format!("{} movidos para _Corrompidos ({} erros).", m, e), is_err: e > 0 });
                        });
                        report.entries.retain(|e| e.status != HealthStatus::Corrupted);
                        report.corrupted_count = 0;
                        report.total = report.entries.len();
                    }
                });
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.health_filter, HealthFilter::All, "Todos");
                ui.selectable_value(&mut self.health_filter, HealthFilter::Corrupted, "Corrompidos");
                ui.selectable_value(&mut self.health_filter, HealthFilter::Warning, "Avisos");
                ui.selectable_value(&mut self.health_filter, HealthFilter::Duplicates, "Duplicados");
                ui.selectable_value(&mut self.health_filter, HealthFilter::Ok, "Íntegros");
                ui.add_sized([190.0, 24.0], egui::TextEdit::singleline(&mut self.health_search).hint_text("Filtrar..."));
            });

            ui.add_space(6.0);
            let q = self.health_search.trim().to_lowercase();
            let visible: Vec<usize> = report
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| match self.health_filter {
                    HealthFilter::All => true,
                    HealthFilter::Corrupted => e.status == HealthStatus::Corrupted,
                    HealthFilter::Warning => e.status == HealthStatus::Warning,
                    HealthFilter::Duplicates => e.is_duplicate,
                    HealthFilter::Ok => e.status == HealthStatus::Ok,
                })
                .filter(|(_, e)| q.is_empty() || e.file_name.to_lowercase().contains(&q))
                .map(|(i, _)| i)
                .collect();

            surface_panel(p).show(ui, |ui| {
                TableBuilder::new(ui)
                    .striped(true)
                    .resizable(true)
                    .cell_layout(Layout::left_to_right(Align::Center))
                    .column(Column::exact(30.0))
                    .column(Column::remainder().at_least(190.0))
                    .column(Column::exact(70.0))
                    .column(Column::exact(78.0))
                    .column(Column::exact(92.0))
                    .column(Column::remainder().at_least(210.0))
                    .header(26.0, |mut h| {
                        h.col(|ui| { ui.label(RichText::new("Sel").size(12.0).color(p.text_muted)); });
                        h.col(|ui| { ui.label(RichText::new("Arquivo").size(12.0).color(p.text_muted)); });
                        h.col(|ui| { ui.label(RichText::new("Tamanho").size(12.0).color(p.text_muted)); });
                        h.col(|ui| { ui.label(RichText::new("Bitrate").size(12.0).color(p.text_muted)); });
                        h.col(|ui| { ui.label(RichText::new("Status").size(12.0).color(p.text_muted)); });
                        h.col(|ui| { ui.label(RichText::new("Diagnóstico").size(12.0).color(p.text_muted)); });
                    })
                    .body(|body| {
                        body.rows(29.0, visible.len(), |mut row| {
                            let idx = visible[row.index()];
                            let e = &mut report.entries[idx];
                            row.col(|ui| { ui.checkbox(&mut e.selected, ""); });
                            row.col(|ui| { ui.label(RichText::new(&e.file_name).color(p.text_primary)).on_hover_text(e.path.display().to_string()); });
                            row.col(|ui| { ui.label(RichText::new(format!("{:.1} MB", e.size_bytes as f64 / (1024.0 * 1024.0))).monospace().color(p.text_muted)); });
                            row.col(|ui| {
                                let txt = e.bitrate_kbps.map(|b| format!("{} kbps", b)).unwrap_or_else(|| "-".into());
                                ui.label(RichText::new(txt).monospace().color(p.text_muted));
                            });
                            row.col(|ui| match e.status {
                                HealthStatus::Ok => status_tag(ui, "Íntegro", p.brand),
                                HealthStatus::Warning => status_tag(ui, "Aviso", p.warn),
                                HealthStatus::Corrupted => status_tag(ui, "Corrompido", p.danger),
                            });
                            row.col(|ui| {
                                let detail = if e.issues.is_empty() { "Sem problemas".to_string() } else { e.issues.join(", ") };
                                ui.add(egui::Label::new(RichText::new(&detail).color(p.text_secondary)).truncate()).on_hover_text(detail);
                            });
                        });
                    });
            });
        }
    }

    // ================= ABA 5: EDITOR & CAPAS =================
    fn render_library_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, p: ThemePalette) {
        self.render_section_header(ui, p, Some("Recorte em lote de capas 1:1, limpeza de nomes e edição ID3v2.3"));

        let rect_covers: Vec<PathBuf> = self.lib_entries.iter().filter(|e| e.cover_dims.is_some() && !e.cover_is_square).map(|e| e.path.clone()).collect();
        let cleanable: Vec<(PathBuf, String)> = self.lib_entries.iter().filter_map(|e| e.suggested_clean_name.clone().map(|n| (e.path.clone(), n))).collect();

        surface_panel(p).show(ui, |ui| {
            let label_w = 104.0;
            let btn_w = 148.0;
            let input_w = (ui.available_width() - label_w - btn_w - 18.0).max(200.0);

            ui.horizontal(|ui| {
                ui.add_sized([label_w, 30.0], egui::Label::new(RichText::new("Pasta de MP3").color(p.text_secondary)));
                ui.add_sized([input_w, 30.0], egui::TextEdit::singleline(&mut self.lib_folder));
                if ui.add(secondary_btn("Escolher e carregar", p, btn_w)).clicked() {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        self.lib_folder = folder.display().to_string();
                        self.start_library_load();
                    }
                }
            });

            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!self.lib_loading, secondary_btn("Recarregar", p, 96.0)).clicked() {
                    self.start_library_load();
                }
                if ui.add_enabled(!rect_covers.is_empty(), secondary_btn(format!("Recortar capas 1:1 ({})", rect_covers.len()), p, 168.0)).clicked() && !self.demo_mode {
                    let tx = self.bg_tx.clone();
                    thread::spawn(move || {
                        let (u, e) = batch_square_crop_covers(&rect_covers);
                        let _ = tx.send(BgMessage::LibraryBatchDone { message: format!("{} capas recortadas para 1:1 ({} erros).", u, e), is_err: e > 0, reload: true });
                    });
                }
                if ui.add_enabled(!cleanable.is_empty(), secondary_btn(format!("Limpar nomes ({})", cleanable.len()), p, 140.0)).clicked() && !self.demo_mode {
                    let tx = self.bg_tx.clone();
                    thread::spawn(move || {
                        let (r, s) = batch_clean_filenames(&cleanable);
                        let _ = tx.send(BgMessage::LibraryBatchDone { message: format!("{} arquivos renomeados ({} ignorados).", r, s), is_err: false, reload: true });
                    });
                }
                ui.add_sized([180.0, 26.0], egui::TextEdit::singleline(&mut self.lib_search).hint_text("Filtrar MP3..."));
            });
        });

        ui.add_space(10.0);

        if let Some(sel_idx) = self.lib_selected {
            if let Some(entry) = self.lib_entries.get(sel_idx) {
                if entry.cover_dims.is_some() {
                    let key = format!("lib_cover_{}", sel_idx);
                    let path_opt = if self.demo_mode { None } else { Some(entry.path.clone()) };
                    self.ensure_cover_preview(ctx, key, sel_idx as u8, path_opt.as_ref());
                } else {
                    self.cover_preview_key = None;
                    self.cover_preview_tex = None;
                }
            }
        }

        let q = self.lib_search.trim().to_lowercase();
        let visible: Vec<usize> = self
            .lib_entries
            .iter()
            .enumerate()
            .filter(|(_, e)| q.is_empty() || e.file_name.to_lowercase().contains(&q) || e.title.to_lowercase().contains(&q) || e.artist.to_lowercase().contains(&q))
            .map(|(i, _)| i)
            .collect();

        let total_w = ui.available_width();
        let gap = 12.0;
        let right_w = 320.0_f32.min(total_w * 0.40).max(270.0);
        let left_w = (total_w - right_w - gap - 6.0).max(320.0);
        let panel_h = ui.available_height().max(320.0);

        let mut clicked_idx = None;
        ui.allocate_ui_with_layout(Vec2::new(total_w, panel_h), Layout::left_to_right(Align::TOP), |ui| {
            ui.vertical(|ui| {
                ui.set_width(left_w);
                ui.set_min_height(panel_h);
                surface_panel(p).show(ui, |ui| {
                    ui.set_width(left_w - 24.0);
                    ui.set_min_height(panel_h - 24.0);
                    ui.horizontal(|ui| {
                        let name_col_w = (left_w - 196.0).max(150.0);
                        ui.allocate_ui_with_layout(Vec2::new(name_col_w, 22.0), Layout::left_to_right(Align::Center), |ui| {
                            ui.set_min_width(name_col_w);
                            ui.label(RichText::new("Faixa / Arquivo").size(11.5).color(p.text_muted));
                        });
                        ui.allocate_ui_with_layout(Vec2::new(82.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                            ui.set_min_width(82.0);
                            ui.label(RichText::new("Capa").size(11.5).color(p.text_muted));
                        });
                        ui.label(RichText::new("Ação").size(11.5).color(p.text_muted));
                    });
                    ui.separator();
                    egui::ScrollArea::vertical().id_salt("lib_list_scroll").show(ui, |ui| {
                        let name_col_w = (left_w - 208.0).max(140.0);
                        for (row_i, &idx) in visible.iter().enumerate() {
                            let e = &self.lib_entries[idx];
                            let is_sel = self.lib_selected == Some(idx);
                            let bg = if is_sel {
                                p.nav_active_bg
                            } else if row_i % 2 == 1 {
                                p.row_stripe
                            } else {
                                Color32::TRANSPARENT
                            };
                            egui::Frame::none()
                                .fill(bg)
                                .rounding(Rounding::same(5.0_f32))
                                .inner_margin(Margin::symmetric(6.0_f32, 6.0_f32))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let txt = if e.title.is_empty() { e.file_name.clone() } else { format!("{} - {}", e.artist, e.title) };
                                        ui.allocate_ui_with_layout(Vec2::new(name_col_w, 24.0), Layout::left_to_right(Align::Center), |ui| {
                                            ui.set_min_width(name_col_w);
                                            ui.add(egui::Label::new(RichText::new(txt).color(if is_sel { p.brand } else { p.text_primary })).truncate())
                                                .on_hover_text(&e.file_name);
                                        });
                                        ui.allocate_ui_with_layout(Vec2::new(82.0, 24.0), Layout::left_to_right(Align::Center), |ui| {
                                            ui.set_min_width(82.0);
                                            match e.cover_dims {
                                                Some((w, h)) if e.cover_is_square => status_tag(ui, &format!("{}x{}", w, h), p.brand),
                                                Some((w, h)) => status_tag(ui, &format!("{}x{}", w, h), p.warn),
                                                None => status_tag(ui, "Sem capa", p.danger),
                                            }
                                        });
                                        if ui.add_sized([52.0, 24.0], egui::Button::new(RichText::new("Editar").size(11.0))).clicked() {
                                            clicked_idx = Some(idx);
                                        }
                                    });
                                });
                        }
                    });
                });
            });

            ui.add_space(gap);

            ui.vertical(|ui| {
                ui.set_width(right_w);
                ui.set_min_height(panel_h);
                surface_panel(p).show(ui, |ui| {
                    ui.set_width(right_w - 24.0);
                    ui.set_min_height(panel_h - 24.0);
                    ui.label(RichText::new("Editor ID3v2.3").strong().size(14.5).color(p.text_primary));
                    ui.add_space(6.0);

                    if let Some(sel_idx) = self.lib_selected {
                        if let Some(entry) = self.lib_entries.get(sel_idx).cloned() {
                            ui.horizontal_top(|ui| {
                                let cap = match entry.cover_dims {
                                    Some((w, h)) if entry.cover_is_square => format!("{}x{} (1:1)", w, h),
                                    Some((w, h)) => format!("{}x{} (recortar)", w, h),
                                    None => "Sem capa".into(),
                                };
                                cover_preview_box(ui, self.cover_preview_tex.as_ref(), &cap, p);
                                ui.vertical(|ui| {
                                    ui.add(egui::Label::new(RichText::new(&entry.file_name).size(11.5).color(p.text_secondary)).wrap());
                                    ui.add_space(8.0);
                                    if ui.add(secondary_btn("Trocar capa (1:1)", p, 136.0)).clicked() && !self.demo_mode {
                                        if let Some(img_path) = rfd::FileDialog::new().add_filter("Imagens", &["jpg", "jpeg", "png", "webp"]).pick_file() {
                                            self.edit_cover_path = Some(img_path);
                                        }
                                    }
                                    if let Some(ref cp) = self.edit_cover_path {
                                        ui.label(RichText::new(cp.file_name().and_then(|n| n.to_str()).unwrap_or("imagem")).size(11.0).color(p.brand));
                                    }
                                });
                            });

                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(4.0);

                            ui.label(RichText::new("Título").size(11.5).color(p.text_muted));
                            ui.add_sized([ui.available_width(), 26.0], egui::TextEdit::singleline(&mut self.edit_title));
                            ui.label(RichText::new("Artista").size(11.5).color(p.text_muted));
                            ui.add_sized([ui.available_width(), 26.0], egui::TextEdit::singleline(&mut self.edit_artist));
                            ui.label(RichText::new("Álbum").size(11.5).color(p.text_muted));
                            ui.add_sized([ui.available_width(), 26.0], egui::TextEdit::singleline(&mut self.edit_album));
                            ui.label(RichText::new("Nº da faixa").size(11.5).color(p.text_muted));
                            ui.add_sized([90.0, 26.0], egui::TextEdit::singleline(&mut self.edit_track));

                            ui.add_space(10.0);
                            if ui.add(primary_btn("Salvar tags", p, 140.0)).clicked() && !self.demo_mode {
                                let path = entry.path.clone();
                                let title = self.edit_title.clone();
                                let artist = self.edit_artist.clone();
                                let album = self.edit_album.clone();
                                let track = self.edit_track.trim().parse::<u32>().ok();
                                let cover = self.edit_cover_path.clone();
                                let tx = self.bg_tx.clone();
                                thread::spawn(move || {
                                    let res = save_single_tag(&path, &title, &artist, &album, track, cover.as_deref());
                                    match res {
                                        Ok(()) => { let _ = tx.send(BgMessage::LibraryBatchDone { message: "Tags salvas em ID3v2.3.".into(), is_err: false, reload: true }); }
                                        Err(e) => { let _ = tx.send(BgMessage::LibraryBatchDone { message: e, is_err: true, reload: false }); }
                                    }
                                });
                            }
                        }
                    } else {
                        ui.label(RichText::new("Selecione uma música na lista e clique em Editar.").color(p.text_muted));
                    }
                });
            });
        });
        if let Some(idx) = clicked_idx {
            self.select_lib_entry(idx);
        }
    }
}

impl eframe::App for AppState {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events(ctx);
        let p = self.palette();

        self.render_sidebar(ctx, p);
        self.render_status_bar(ctx, p);

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(p.bg_canvas).inner_margin(Margin::symmetric(20.0_f32, 16.0_f32)))
            .show(ctx, |ui| match self.tab {
                ActiveTab::Download => self.render_download_tab(ui, p),
                ActiveTab::Organize => self.render_organize_tab(ui, p),
                ActiveTab::Metadata => self.render_metadata_tab(ctx, ui, p),
                ActiveTab::Health => self.render_health_tab(ui, p),
                ActiveTab::Library => self.render_library_tab(ctx, ui, p),
            });
    }
}

fn load_app_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icon.png");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData { rgba: img.into_raw(), width, height })
}

fn main() -> eframe::Result<()> {
    let cli = CliConfig::from_args();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1180.0, 740.0])
        .with_min_inner_size([900.0, 580.0]);

    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "MP3 Tool",
        options,
        Box::new(move |cc| {
            let p = if cli.dark_mode { DARK_PALETTE } else { LIGHT_PALETTE };
            apply_theme(&cc.egui_ctx, p);
            Ok(Box::new(AppState::new(&cc.egui_ctx, cli)))
        }),
    )
}
