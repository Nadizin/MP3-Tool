#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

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

use eframe::egui::{self, Color32, RichText, Rounding, Stroke, Vec2};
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

// Paleta Slate / AMOLED refinada
const BG_MAIN: Color32 = Color32::from_rgb(12, 14, 20);
const BG_CARD: Color32 = Color32::from_rgb(20, 24, 34);
const BG_ELEVATED: Color32 = Color32::from_rgb(28, 33, 48);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(41, 48, 66);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(241, 245, 249);
const TEXT_MUTED: Color32 = Color32::from_rgb(148, 163, 184);
const ACCENT_GREEN: Color32 = Color32::from_rgb(34, 197, 94);
const ACCENT_BLUE: Color32 = Color32::from_rgb(56, 189, 248);
const ACCENT_INDIGO: Color32 = Color32::from_rgb(99, 102, 241);
const ACCENT_AMBER: Color32 = Color32::from_rgb(245, 158, 11);
const ACCENT_RED: Color32 = Color32::from_rgb(244, 63, 94);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Download,
    Organize,
    Metadata,
    Health,
    Library,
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

struct DownloadRowItem {
    track: PlaylistTrack,
    selected: bool,
    already_exists: bool,
    state: TrackDownloadState,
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

struct AppState {
    tab: ActiveTab,
    status_msg: Option<(bool, String)>,

    // Canal genérico de operações rápidas em background
    bg_tx: mpsc::Sender<BgMessage>,
    bg_rx: Receiver<BgMessage>,

    // Estado dos motores (yt-dlp + ffmpeg)
    engine_status: EngineStatus,
    is_updating_engine: bool,

    // ===== ABA 1: BAIXAR (YOUTUBE) =====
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
    dl_queue_map: Vec<usize>, // pos na fila -> índice em dl_items

    // ===== ABA 2: ORGANIZAR DATAS =====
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

    // ===== ABA 3: PREENCHER METADADOS =====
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

    // ===== ABA 4: VERIFICAR SAÚDE =====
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

    // ===== ABA 4: BIBLIOTECA & TAGS =====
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
    fn new() -> Self {
        let (bg_tx, bg_rx) = mpsc::channel();
        let default_music = dirs::audio_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_default();

        let state = Self {
            tab: ActiveTab::Download,
            status_msg: None,
            bg_tx,
            bg_rx,
            engine_status: EngineStatus::default(),
            is_updating_engine: true,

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

        // Checagem inicial 100% em background (startup instantâneo, zero travada!)
        let tx = state.bg_tx.clone();
        thread::spawn(move || {
            let status = ytdlp::ensure_or_update_ytdlp(false)
                .unwrap_or_else(|_| ytdlp::get_status_blocking());
            let _ = tx.send(BgMessage::EngineChecked(status));
        });

        state
    }

    fn has_active_bg_work(&self) -> bool {
        self.is_updating_engine
            || self.dl_is_loading
            || self.dl_is_downloading
            || self.org_is_loading
            || self.org_is_applying
            || self.org_recompute_due.is_some()
            || self.meta_scanning
            || self.meta_applying
            || self.meta_manual_searching
            || self.health_scanning
            || self.lib_loading
    }

    fn start_engine_update(&mut self, force: bool) {
        if self.is_updating_engine {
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

    // ===== AÇÕES ABA 1: DOWNLOADER =====
    fn start_dl_load(&mut self) {
        let url = self.dl_url.trim().to_string();
        if url.is_empty() {
            self.status_msg = Some((
                true,
                "Cole o link da playlist ou música do YouTube / YouTube Music.".into(),
            ));
            return;
        }
        let folder = PathBuf::from(self.dl_folder.trim());
        let force = self.dl_force_ytdlp;
        let tx = self.bg_tx.clone();
        self.dl_is_loading = true;
        self.status_msg = Some((false, "Buscando músicas do YouTube...".into()));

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
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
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
        self.status_msg = Some((
            false,
            format!("Iniciando download de {} música(s)...", selected_tracks.len()),
        ));

        thread::spawn(move || {
            run_download_queue(selected_tracks, opts, tx, cancel);
        });
    }

    // ===== AÇÕES ABA 2: ORGANIZADOR =====
    fn start_org_analysis(&mut self) {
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
                Ok(FetchPayload {
                    playlist,
                    files,
                    engine,
                })
            })();
            let _ = tx.send(BgMessage::OrganizeLoaded(res));
        });
    }

    fn schedule_org_recompute(&mut self, immediate: bool) {
        if self.org_playlist.is_none() || self.org_files.is_none() {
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
        let Some(ref analysis) = self.org_analysis else {
            return;
        };
        let mut rows = analysis.rows.clone();
        let tx = self.bg_tx.clone();
        self.org_is_applying = true;
        self.status_msg = Some((false, "Aplicando datas de modificação...".into()));
        thread::spawn(move || {
            let (adj, ign, err) = apply_timestamps(&mut rows);
            let _ = tx.send(BgMessage::OrganizeApplied {
                rows,
                adj,
                ign,
                err,
            });
        });
    }

    // ===== AÇÕES ABA 3: PREENCHER METADADOS =====
    fn start_meta_scan(&mut self) {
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
        self.status_msg = Some((false, "Buscando metadados online (iTunes / Deezer)...".into()));
        let mode = self.meta_filter;
        thread::spawn(move || {
            scan_and_fetch_metadata(folder, mode, tx, cancel);
        });
    }

    fn start_meta_apply(&mut self) {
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
        self.status_msg = Some((
            false,
            format!("Aplicando metadados em {} música(s)...", to_apply.len()),
        ));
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

    // ===== AÇÕES ABA 4: SAÚDE =====
    fn start_health_scan(&mut self) {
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
        self.status_msg = Some((false, "Escaneando integridade dos arquivos...".into()));
        let mode = self.health_mode;
        let rec = self.health_recursive;
        thread::spawn(move || {
            scan_folder_health(folder, mode, rec, tx, cancel);
        });
    }

    // ===== AÇÕES ABA 4: BIBLIOTECA =====
    fn start_library_load(&mut self) {
        let folder = PathBuf::from(self.lib_folder.trim());
        if !folder.is_dir() {
            self.status_msg = Some((true, "Selecione uma pasta válida para carregar a biblioteca.".into()));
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
        // Debounce do slider de sensibilidade
        if let Some(due) = self.org_recompute_due {
            if Instant::now() >= due {
                self.org_recompute_due = None;
                self.spawn_org_recompute();
            } else {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }

        // Eventos genéricos em background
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
                            let ver = status
                                .ytdlp_version
                                .clone()
                                .unwrap_or_else(|| "pronto".into());
                            self.engine_status = status;
                            self.status_msg =
                                Some((false, format!("Motor yt-dlp atualizado ({}).", ver)));
                        }
                        Err(e) => {
                            self.status_msg =
                                Some((true, format!("Erro ao atualizar yt-dlp: {}", e)));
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
                            if existing_count > 0 && existing_count < total {
                                self.status_msg = Some((
                                    false,
                                    format!(
                                        "{} faixa(s) carregadas ({} já existem na pasta — só as faltantes foram marcadas).",
                                        total, existing_count
                                    ),
                                ));
                            } else {
                                self.status_msg = Some((
                                    false,
                                    format!(
                                        "{} faixa(s) carregadas via {}.",
                                        total,
                                        payload.engine.label()
                                    ),
                                ));
                            }
                        }
                        Err(e) => {
                            self.status_msg = Some((true, e));
                        }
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
                            self.status_msg = Some((
                                false,
                                format!("Dados carregados via {}. Pareando músicas...", payload.engine.label()),
                            ));
                        }
                        Err(e) => {
                            self.status_msg = Some((true, e));
                        }
                    }
                }
                BgMessage::OrganizeRecomputed(seq, analysis) => {
                    if seq == self.org_recompute_seq {
                        self.status_msg = Some((
                            false,
                            format!(
                                "Análise pronta: {}/{} músicas correspondidas.",
                                analysis.summary.matched_count, analysis.summary.total_yt
                            ),
                        ));
                        self.org_analysis = Some(analysis);
                    }
                }
                BgMessage::OrganizeApplied {
                    rows,
                    adj,
                    ign,
                    err,
                } => {
                    self.org_is_applying = false;
                    if let Some(ref mut a) = self.org_analysis {
                        a.rows = rows;
                    }
                    if err == 0 {
                        self.status_msg = Some((
                            false,
                            format!(
                                "Sincronização concluída! {} ajustadas | {} ignoradas.",
                                adj, ign
                            ),
                        ));
                    } else {
                        self.status_msg = Some((
                            true,
                            format!(
                                "Concluído com avisos: {} ajustadas | {} ignoradas | {} erros.",
                                adj, ign, err
                            ),
                        ));
                    }
                }
                BgMessage::LibraryLoaded(res) => {
                    self.lib_loading = false;
                    match res {
                        Ok(entries) => {
                            let count = entries.len();
                            self.lib_entries = entries;
                            self.status_msg =
                                Some((false, format!("{} arquivo(s) MP3 carregados.", count)));
                        }
                        Err(e) => {
                            self.status_msg = Some((true, e));
                        }
                    }
                }
                BgMessage::LibraryBatchDone {
                    message,
                    is_err,
                    reload,
                } => {
                    self.status_msg = Some((is_err, message));
                    if reload {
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
                        self.status_msg = Some((false, "Metadados atualizados pela busca manual!".into()));
                    } else {
                        self.status_msg = Some((true, "Nenhum resultado encontrado para essa busca.".into()));
                    }
                }
            }
        }

        // Eventos da fila de download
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
                    DownloadEvent::Finished {
                        done,
                        skipped,
                        failed,
                        cancelled,
                    } => {
                        dl_finished = true;
                        let prefix = if cancelled {
                            "Download cancelado."
                        } else {
                            "Fila concluída!"
                        };
                        self.status_msg = Some((
                            failed > 0,
                            format!(
                                "{} {} baixadas | {} puladas | {} falhas.",
                                prefix, done, skipped, failed
                            ),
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
            // Atualiza status do FFmpeg caso tenha sido baixado agora
            let tx = self.bg_tx.clone();
            thread::spawn(move || {
                let _ = tx.send(BgMessage::EngineChecked(ytdlp::get_status_blocking()));
            });
        }

        // Eventos do buscador/aplicador de metadados
        let mut meta_finished = false;
        if let Some(ref rx) = self.meta_rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    EnrichEvent::Progress {
                        done,
                        total,
                        current_file,
                    } => {
                        self.meta_progress = (done, total, current_file);
                    }
                    EnrichEvent::Finished(items) => {
                        meta_finished = true;
                        let count = items.len();
                        let found_online = items
                            .iter()
                            .filter(|it| {
                                it.found
                                    .as_ref()
                                    .map(|f| f.source != "Arquivo")
                                    .unwrap_or(false)
                            })
                            .count();
                        self.meta_items = items;
                        self.status_msg = Some((
                            false,
                            if count == 0 {
                                "Nenhum MP3 precisando de metadados foi encontrado nessa pasta."
                                    .into()
                            } else {
                                format!(
                                    "{} música(s) analisadas | {} encontradas online (iTunes/Deezer).",
                                    count, found_online
                                )
                            },
                        ));
                    }
                    EnrichEvent::ApplyProgress { done, total } => {
                        self.meta_progress = (done, total, "Gravando ID3v2.3...".into());
                    }
                    EnrichEvent::ApplyDone {
                        updated,
                        skipped,
                        errors,
                        results,
                    } => {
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
                                    Err(e) => {
                                        item.apply_status = Some(Err(e));
                                    }
                                }
                            }
                        }
                        self.status_msg = Some((
                            errors > 0,
                            format!(
                                "Metadados gravados em ID3v2.3! {} atualizadas | {} puladas | {} erros.",
                                updated, skipped, errors
                            ),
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

        // Eventos do verificador de saúde
        let mut health_finished = false;
        if let Some(ref rx) = self.health_rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    HealthEvent::Progress { done, total } => {
                        self.health_progress = (done, total);
                    }
                    HealthEvent::Done(report) => {
                        health_finished = true;
                        self.status_msg = Some((
                            report.corrupted_count > 0,
                            format!(
                                "Escaneamento concluído: {} arquivos | {} corrompidos | {} avisos | {} duplicados.",
                                report.total,
                                report.corrupted_count,
                                report.warning_count,
                                report.duplicate_count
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

fn apply_modern_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_MAIN;
    visuals.panel_fill = BG_MAIN;
    visuals.extreme_bg_color = Color32::from_rgb(8, 10, 15);
    visuals.faint_bg_color = BG_CARD;

    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.rounding = Rounding::same(8.0_f32);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.rounding = Rounding::same(8.0_f32);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(38, 45, 64);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT_BLUE);
    visuals.widgets.hovered.rounding = Rounding::same(8.0_f32);

    visuals.widgets.active.bg_fill = Color32::from_rgb(46, 56, 78);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_GREEN);
    visuals.widgets.active.rounding = Rounding::same(8.0_f32);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(34, 197, 94, 55);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT_GREEN);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.interact_size.y = 28.0;
    ctx.set_style(style);
}

fn card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(10.0_f32))
        .inner_margin(egui::Margin::same(12.0_f32))
}

fn kpi_card(ui: &mut egui::Ui, label: &str, value: &str, accent: Color32) {
    egui::Frame::none()
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(8.0_f32))
        .inner_margin(egui::Margin::symmetric(12.0_f32, 7.0_f32))
        .show(ui, |ui| {
            ui.set_min_width(110.0);
            ui.label(RichText::new(label).size(10.5).color(TEXT_MUTED));
            ui.label(RichText::new(value).size(19.0).strong().color(accent));
        });
}

fn pill_badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30);
    egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 90),
        ))
        .rounding(Rounding::same(12.0_f32))
        .inner_margin(egui::Margin::symmetric(8.0_f32, 2.0_f32))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).strong().color(color));
        });
}

impl AppState {
    fn render_header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("MP3 Tool")
                            .size(22.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    pill_badge(ui, "v2.0", ACCENT_INDIGO);
                });
                ui.label(
                    RichText::new("Cada ferramenta separada em sua aba • Baixar, Organizar, Metadados, Saúde e Editor")
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !self.is_updating_engine,
                        egui::Button::new("Atualizar Motor"),
                    )
                    .clicked()
                {
                    self.start_engine_update(true);
                }

                if self.engine_status.ffmpeg_installed {
                    pill_badge(ui, "FFmpeg OK", ACCENT_GREEN);
                } else {
                    pill_badge(ui, "FFmpeg auto", ACCENT_AMBER);
                }

                if self.is_updating_engine {
                    ui.spinner();
                    pill_badge(ui, "Verificando...", ACCENT_BLUE);
                } else if let Some(ref ver) = self.engine_status.ytdlp_version {
                    pill_badge(ui, &format!("yt-dlp {}", ver), ACCENT_GREEN);
                } else {
                    pill_badge(ui, "Motor Nativo", ACCENT_BLUE);
                }
            });
        });

        ui.add_space(8.0);

        // Barra de abas (cada função separada!)
        ui.horizontal_wrapped(|ui| {
            let tabs = [
                (ActiveTab::Download, "Baixar (YouTube)"),
                (ActiveTab::Organize, "Organizar Datas"),
                (ActiveTab::Metadata, "Preencher Metadados"),
                (ActiveTab::Health, "Verificar Saúde"),
                (ActiveTab::Library, "Editor & Capas"),
            ];
            for (t, label) in tabs {
                let selected = self.tab == t;
                let btn = egui::Button::new(
                    RichText::new(label)
                        .strong()
                        .color(if selected { Color32::WHITE } else { TEXT_MUTED }),
                )
                .fill(if selected {
                    Color32::from_rgb(37, 99, 235)
                } else {
                    BG_CARD
                })
                .min_size(Vec2::new(138.0, 32.0));
                if ui.add(btn).clicked() {
                    self.tab = t;
                }
            }
        });
    }

    fn render_status_banner(&self, ui: &mut egui::Ui) {
        if let Some((is_err, ref msg)) = self.status_msg {
            ui.add_space(6.0);
            let color = if is_err { ACCENT_RED } else { ACCENT_GREEN };
            let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 22);
            egui::Frame::none()
                .fill(bg)
                .stroke(Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 80),
                ))
                .rounding(Rounding::same(8.0_f32))
                .inner_margin(egui::Margin::symmetric(12.0_f32, 6.0_f32))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(msg).color(color).size(12.5));
                });
        }
    }

    // ================= ABA 1: BAIXAR =================
    fn render_download_tab(&mut self, ui: &mut egui::Ui) {
        card_frame().show(ui, |ui| {
            let label_w = 115.0;
            let btn_w = 135.0;
            let input_w = (ui.available_width() - label_w - btn_w - 20.0).max(240.0);

            ui.horizontal(|ui| {
                ui.add_sized([label_w, 30.0], egui::Label::new(RichText::new("Link YouTube:").strong()));
                ui.add_sized(
                    [input_w, 30.0],
                    egui::TextEdit::singleline(&mut self.dl_url)
                        .hint_text("Playlist (?list=...) ou música (watch?v=... / youtu.be/...)"),
                );
                if ui
                    .add_enabled(
                        !self.dl_is_loading && !self.dl_is_downloading,
                        egui::Button::new(RichText::new("Carregar Faixas").strong())
                            .fill(Color32::from_rgb(37, 99, 235))
                            .min_size(Vec2::new(btn_w, 30.0)),
                    )
                    .clicked()
                {
                    self.start_dl_load();
                }
            });

            ui.horizontal(|ui| {
                ui.add_sized([label_w, 30.0], egui::Label::new(RichText::new("Pasta Destino:").strong()));
                ui.add_sized(
                    [input_w, 30.0],
                    egui::TextEdit::singleline(&mut self.dl_folder)
                        .hint_text("Onde os arquivos MP3 serão salvos"),
                );
                if ui
                    .add_sized([btn_w, 30.0], egui::Button::new("Escolher Pasta..."))
                    .clicked()
                {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        self.dl_folder = folder.display().to_string();
                    }
                }
            });

            ui.separator();

            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Qualidade:").color(TEXT_MUTED));
                egui::ComboBox::from_id_salt("dl_quality")
                    .selected_text(self.dl_quality.label())
                    .show_ui(ui, |ui| {
                        for q in [
                            AudioQuality::Kbps320,
                            AudioQuality::Kbps256,
                            AudioQuality::Kbps192,
                            AudioQuality::Kbps128,
                        ] {
                            ui.selectable_value(&mut self.dl_quality, q, q.label());
                        }
                    });

                ui.separator();
                ui.label(RichText::new("Nome:").color(TEXT_MUTED));
                egui::ComboBox::from_id_salt("dl_pattern")
                    .selected_text(self.dl_pattern.label())
                    .show_ui(ui, |ui| {
                        for p in [
                            FilenamePattern::ArtistTitle,
                            FilenamePattern::TitleOnly,
                            FilenamePattern::NumberArtistTitle,
                        ] {
                            ui.selectable_value(&mut self.dl_pattern, p, p.label());
                        }
                    });

                ui.separator();
                ui.label(RichText::new("Álbum (opcional):").color(TEXT_MUTED));
                ui.add_sized(
                    [150.0, 24.0],
                    egui::TextEdit::singleline(&mut self.dl_album_override).hint_text("Usar original"),
                );
            });

            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.dl_crop_square, "Recortar capa 1:1 (sem bordas pretas)");
                ui.checkbox(&mut self.dl_clean_tags, "Limpar título & gravar ID3v2.3");
                ui.checkbox(&mut self.dl_auto_organize, "Organizar datas ao terminar");
                ui.checkbox(&mut self.dl_skip_existing, "Pular existentes");
                ui.checkbox(&mut self.dl_force_ytdlp, "Usar yt-dlp direto");
            });

            if let Some((prog, ref msg)) = self.dl_engine_banner {
                ui.add(egui::ProgressBar::new(prog).text(msg.clone()));
            }
        });

        ui.add_space(8.0);

        if !self.dl_items.is_empty() {
            let selected_count = self.dl_items.iter().filter(|i| i.selected).count();
            let done_count = self
                .dl_items
                .iter()
                .filter(|i| matches!(i.state, TrackDownloadState::Done(_)))
                .count();

            card_frame().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{}  ({} faixas | {} selecionadas)",
                            self.dl_playlist_title,
                            self.dl_items.len(),
                            selected_count
                        ))
                        .strong(),
                    );
                    ui.separator();
                    if ui.button("Todas").clicked() {
                        for it in &mut self.dl_items {
                            it.selected = true;
                        }
                    }
                    if ui.button("Nenhuma").clicked() {
                        for it in &mut self.dl_items {
                            it.selected = false;
                        }
                    }
                    if ui.button("Só Faltantes").clicked() {
                        for it in &mut self.dl_items {
                            it.selected = !it.already_exists;
                        }
                    }
                    ui.add_sized(
                        [180.0, 24.0],
                        egui::TextEdit::singleline(&mut self.dl_search).hint_text("Filtrar..."),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.dl_is_downloading {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Cancelar").strong())
                                        .fill(ACCENT_RED)
                                        .min_size(Vec2::new(110.0, 30.0)),
                                )
                                .clicked()
                            {
                                self.dl_cancel.store(true, Ordering::Relaxed);
                            }
                            ui.spinner();
                        } else if ui
                            .add_enabled(
                                selected_count > 0,
                                egui::Button::new(
                                    RichText::new(format!("Baixar ({})", selected_count)).strong(),
                                )
                                .fill(Color32::from_rgb(22, 163, 74))
                                .min_size(Vec2::new(130.0, 30.0)),
                            )
                            .clicked()
                        {
                            self.start_dl_queue();
                        }
                    });
                });

                if self.dl_is_downloading || done_count > 0 {
                    let total_q = self.dl_queue_map.len().max(1) as f32;
                    let finished_q = self
                        .dl_queue_map
                        .iter()
                        .filter(|&&idx| {
                            self.dl_items
                                .get(idx)
                                .map(|i| {
                                    matches!(
                                        i.state,
                                        TrackDownloadState::Done(_)
                                            | TrackDownloadState::Skipped(_)
                                            | TrackDownloadState::Failed(_)
                                    )
                                })
                                .unwrap_or(false)
                        })
                        .count() as f32;
                    ui.add_space(4.0);
                    ui.add(
                        egui::ProgressBar::new(finished_q / total_q)
                            .text(format!("{:.0}/{:.0} processadas", finished_q, total_q)),
                    );
                }
            });

            ui.add_space(6.0);

            let q = self.dl_search.trim().to_lowercase();
            let visible_indices: Vec<usize> = self
                .dl_items
                .iter()
                .enumerate()
                .filter(|(_, it)| {
                    if q.is_empty() {
                        true
                    } else {
                        it.track.title.to_lowercase().contains(&q)
                            || it.track.artist.to_lowercase().contains(&q)
                    }
                })
                .map(|(i, _)| i)
                .collect();

            card_frame().show(ui, |ui| {
                TableBuilder::new(ui)
                    .striped(true)
                    .resizable(true)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .column(Column::exact(34.0))
                    .column(Column::exact(38.0))
                    .column(Column::remainder().at_least(260.0))
                    .column(Column::exact(150.0))
                    .column(Column::exact(64.0))
                    .column(Column::exact(150.0))
                    .header(26.0, |mut h| {
                        h.col(|ui| {
                            ui.label(RichText::new("Sel").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("#").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Música").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Artista / Canal").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Duração").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Status").strong().color(TEXT_MUTED));
                        });
                    })
                    .body(|body| {
                        body.rows(28.0, visible_indices.len(), |mut row| {
                            let idx = visible_indices[row.index()];
                            let item = &mut self.dl_items[idx];
                            row.col(|ui| {
                                ui.checkbox(&mut item.selected, "");
                            });
                            row.col(|ui| {
                                ui.label(
                                    RichText::new(item.track.index.to_string()).color(TEXT_MUTED),
                                );
                            });
                            row.col(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(&item.track.title)
                                        .on_hover_text(&item.track.title);
                                    if item.already_exists {
                                        pill_badge(ui, "na pasta", ACCENT_AMBER);
                                    }
                                });
                            });
                            row.col(|ui| {
                                ui.label(RichText::new(&item.track.artist).color(TEXT_MUTED));
                            });
                            row.col(|ui| {
                                ui.label(
                                    RichText::new(item.track.duration_label()).color(TEXT_MUTED),
                                );
                            });
                            row.col(|ui| match &item.state {
                                TrackDownloadState::Queued => {
                                    ui.label(RichText::new("Aguardando").color(TEXT_MUTED));
                                }
                                TrackDownloadState::Downloading(p) => {
                                    ui.add(
                                        egui::ProgressBar::new(*p)
                                            .desired_width(135.0)
                                            .text(format!("{:.0}%", p * 100.0)),
                                    );
                                }
                                TrackDownloadState::Converting => {
                                    pill_badge(ui, "Convertendo...", ACCENT_BLUE);
                                }
                                TrackDownloadState::Tagging => {
                                    pill_badge(ui, "Capa 1:1 & Tags", ACCENT_INDIGO);
                                }
                                TrackDownloadState::Done(path) => {
                                    pill_badge(ui, "Concluído", ACCENT_GREEN);
                                    ui.label("").on_hover_text(path.display().to_string());
                                }
                                TrackDownloadState::Skipped(why) => {
                                    pill_badge(ui, why, ACCENT_AMBER);
                                }
                                TrackDownloadState::Failed(err) => {
                                    pill_badge(ui, "Erro", ACCENT_RED);
                                    ui.label("").on_hover_text(err);
                                }
                            });
                        });
                    });
            });
        } else if !self.dl_is_loading {
            card_frame().show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    ui.label(
                        RichText::new("Cole um link de playlist ou música do YouTube acima e clique em Carregar Faixas.")
                            .color(TEXT_MUTED)
                            .size(14.0),
                    );
                    ui.label(
                        RichText::new("O MP3 Tool baixa o FFmpeg e yt-dlp automaticamente, recorta as capas para 1:1 e grava tags ID3v2.3.")
                            .color(TEXT_MUTED)
                            .size(12.0),
                    );
                    ui.add_space(28.0);
                });
            });
        }
    }

    // ================= ABA 2: ORGANIZAR DATAS =================
    fn render_organize_tab(&mut self, ui: &mut egui::Ui) {
        card_frame().show(ui, |ui| {
            let label_w = 125.0;
            let btn_w = 130.0;
            let input_w = (ui.available_width() - label_w - btn_w - 20.0).max(240.0);

            ui.horizontal(|ui| {
                ui.add_sized([label_w, 30.0], egui::Label::new(RichText::new("Playlist YouTube:").strong()));
                ui.add_sized(
                    [input_w, 30.0],
                    egui::TextEdit::singleline(&mut self.org_url)
                        .hint_text("https://www.youtube.com/playlist?list=..."),
                );
                if ui.add_sized([btn_w, 30.0], egui::Button::new("Limpar")).clicked() {
                    self.org_url.clear();
                }
            });

            ui.horizontal(|ui| {
                ui.add_sized([label_w, 30.0], egui::Label::new(RichText::new("Pasta de Músicas:").strong()));
                ui.add_sized(
                    [input_w, 30.0],
                    egui::TextEdit::singleline(&mut self.org_folder)
                        .hint_text("Selecione a pasta com .mp3, .m4a, .flac..."),
                );
                if ui
                    .add_sized([btn_w, 30.0], egui::Button::new("Escolher Pasta..."))
                    .clicked()
                {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        self.org_folder = folder.display().to_string();
                    }
                }
            });

            ui.separator();

            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Sensibilidade:").color(TEXT_MUTED));
                if ui
                    .add(
                        egui::Slider::new(&mut self.org_cutoff, 0.40..=0.90)
                            .step_by(0.05)
                            .fixed_decimals(2),
                    )
                    .changed()
                {
                    changed = true;
                }
                ui.separator();
                ui.label(RichText::new("Intervalo:").color(TEXT_MUTED));
                egui::ComboBox::from_id_salt("org_spacing")
                    .selected_text(match self.org_spacing {
                        SpacingMode::Days => "Dias (padrão)",
                        SpacingMode::Hours => "Horas",
                        SpacingMode::Seconds => "Segundos (5s)",
                    })
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut self.org_spacing, SpacingMode::Days, "Dias (padrão)")
                            .changed();
                        changed |= ui
                            .selectable_value(&mut self.org_spacing, SpacingMode::Hours, "Horas")
                            .changed();
                        changed |= ui
                            .selectable_value(
                                &mut self.org_spacing,
                                SpacingMode::Seconds,
                                "Segundos (5s)",
                            )
                            .changed();
                    });
                ui.separator();
                changed |= ui.checkbox(&mut self.org_reverse, "Inverter ordem").changed();
                ui.separator();
                ui.checkbox(&mut self.org_force_ytdlp, "Usar yt-dlp direto");
            });

            if changed {
                self.schedule_org_recompute(false);
            }

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !self.org_is_loading && !self.org_is_applying,
                        egui::Button::new(RichText::new("1. Analisar Playlist & Pasta").strong())
                            .fill(Color32::from_rgb(37, 99, 235))
                            .min_size(Vec2::new(210.0, 32.0)),
                    )
                    .clicked()
                {
                    self.start_org_analysis();
                }

                let can_sync = !self.org_is_loading
                    && !self.org_is_applying
                    && self
                        .org_analysis
                        .as_ref()
                        .map(|a| a.summary.matched_count > 0)
                        .unwrap_or(false);

                if ui
                    .add_enabled(
                        can_sync,
                        egui::Button::new(RichText::new("2. Sincronizar Datas").strong())
                            .fill(Color32::from_rgb(22, 163, 74))
                            .min_size(Vec2::new(190.0, 32.0)),
                    )
                    .clicked()
                {
                    self.start_org_apply();
                }

                if self.org_is_loading || self.org_is_applying {
                    ui.spinner();
                    ui.label(RichText::new("Processando...").color(ACCENT_BLUE));
                }
            });
        });

        ui.add_space(8.0);

        if let Some(ref analysis) = self.org_analysis {
            let s = &analysis.summary;
            let pl_title = self
                .org_playlist
                .as_ref()
                .map(|p| p.playlist_title.as_str())
                .unwrap_or("");

            card_frame().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    kpi_card(ui, "YOUTUBE", &s.total_yt.to_string(), TEXT_PRIMARY);
                    kpi_card(ui, "NA PASTA", &s.total_files.to_string(), ACCENT_BLUE);
                    kpi_card(ui, "CORRESPONDIDAS", &s.matched_count.to_string(), ACCENT_GREEN);
                    kpi_card(
                        ui,
                        "NÃO ENCONTRADAS",
                        &s.unmatched_count.to_string(),
                        if s.unmatched_count > 0 {
                            ACCENT_AMBER
                        } else {
                            TEXT_MUTED
                        },
                    );
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("Playlist: {}", pl_title)).strong());
                    ui.separator();
                    ui.label(RichText::new(format!("YT: {}", s.yt_pattern)).color(TEXT_MUTED));
                    ui.separator();
                    ui.label(RichText::new(format!("Pasta: {}", s.folder_pattern)).color(TEXT_MUTED));
                    if let Some(eng) = self.org_engine {
                        ui.separator();
                        ui.label(RichText::new(eng.label()).color(ACCENT_BLUE));
                    }
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.add_sized(
                        [220.0, 24.0],
                        egui::TextEdit::singleline(&mut self.org_search)
                            .hint_text("Filtrar por nome..."),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.selectable_value(
                            &mut self.org_filter,
                            MatchFilter::UnmatchedOnly,
                            "Não encontradas",
                        );
                        ui.selectable_value(
                            &mut self.org_filter,
                            MatchFilter::MatchedOnly,
                            "Encontradas",
                        );
                        ui.selectable_value(&mut self.org_filter, MatchFilter::All, "Todas");
                    });
                });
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
                        || r.matched_file
                            .as_ref()
                            .map(|f| f.file_name.to_lowercase().contains(&q))
                            .unwrap_or(false)
                })
                .collect();

            card_frame().show(ui, |ui| {
                TableBuilder::new(ui)
                    .striped(true)
                    .resizable(true)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .column(Column::exact(38.0))
                    .column(Column::remainder().at_least(190.0))
                    .column(Column::remainder().at_least(190.0))
                    .column(Column::exact(70.0))
                    .column(Column::exact(126.0))
                    .column(Column::exact(96.0))
                    .header(26.0, |mut h| {
                        h.col(|ui| {
                            ui.label(RichText::new("#").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Música (YouTube)").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Arquivo Local").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Match").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Nova Data").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Status").strong().color(TEXT_MUTED));
                        });
                    })
                    .body(|body| {
                        body.rows(26.0, filtered.len(), |mut row| {
                            let r = filtered[row.index()];
                            row.col(|ui| {
                                ui.label(RichText::new(r.playlist_index.to_string()).color(TEXT_MUTED));
                            });
                            row.col(|ui| {
                                let label = if r.yt_artist.is_empty() {
                                    r.yt_title.clone()
                                } else {
                                    format!("{} — {}", r.yt_title, r.yt_artist)
                                };
                                ui.label(label).on_hover_text(&r.yt_title);
                            });
                            row.col(|ui| {
                                if let Some(ref f) = r.matched_file {
                                    ui.label(&f.file_name)
                                        .on_hover_text(f.path.display().to_string());
                                } else {
                                    ui.label(RichText::new("não encontrado").color(ACCENT_RED));
                                }
                            });
                            row.col(|ui| {
                                if r.matched_file.is_some() {
                                    let pct = r.score * 100.0;
                                    let c = if pct >= 85.0 {
                                        ACCENT_GREEN
                                    } else if pct >= 70.0 {
                                        ACCENT_BLUE
                                    } else {
                                        ACCENT_AMBER
                                    };
                                    pill_badge(ui, &format!("{:.0}%", pct), c);
                                } else {
                                    ui.label(RichText::new("-").color(TEXT_MUTED));
                                }
                            });
                            row.col(|ui| {
                                if let Some(dt) = r.planned_date {
                                    ui.label(
                                        RichText::new(dt.format("%d/%m/%Y %H:%M").to_string())
                                            .color(TEXT_MUTED),
                                    );
                                } else {
                                    ui.label(RichText::new("-").color(TEXT_MUTED));
                                }
                            });
                            row.col(|ui| match &r.apply_status {
                                Some(Ok(())) => pill_badge(ui, "Aplicado", ACCENT_GREEN),
                                Some(Err(e)) => {
                                    pill_badge(ui, "Erro", ACCENT_RED);
                                    ui.label("").on_hover_text(e);
                                }
                                None => {
                                    if r.matched_file.is_some() {
                                        pill_badge(ui, "Pronto", ACCENT_BLUE);
                                    } else {
                                        pill_badge(ui, "Ignorado", ACCENT_AMBER);
                                    }
                                }
                            });
                        });
                    });
            });
        }
    }

    // ================= ABA 3: PREENCHER METADADOS =================
    fn render_metadata_tab(&mut self, ui: &mut egui::Ui) {
        card_frame().show(ui, |ui| {
            let label_w = 120.0;
            let btn_w = 140.0;
            let input_w = (ui.available_width() - label_w - btn_w - 20.0).max(240.0);

            ui.horizontal(|ui| {
                ui.add_sized(
                    [label_w, 30.0],
                    egui::Label::new(RichText::new("Pasta de MP3:").strong()),
                );
                ui.add_sized(
                    [input_w, 30.0],
                    egui::TextEdit::singleline(&mut self.meta_folder)
                        .hint_text("Selecione a pasta com MP3s sem metadados ou capa"),
                );
                if ui
                    .add_sized([btn_w, 30.0], egui::Button::new("Escolher Pasta..."))
                    .clicked()
                {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        self.meta_folder = folder.display().to_string();
                    }
                }
            });

            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Filtro:").color(TEXT_MUTED));
                egui::ComboBox::from_id_salt("meta_filter_combo")
                    .selected_text(self.meta_filter.label())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.meta_filter,
                            EnrichFilterMode::MissingMetadataOrCover,
                            EnrichFilterMode::MissingMetadataOrCover.label(),
                        );
                        ui.selectable_value(
                            &mut self.meta_filter,
                            EnrichFilterMode::AllMp3s,
                            EnrichFilterMode::AllMp3s.label(),
                        );
                    });

                ui.separator();
                ui.checkbox(&mut self.meta_embed_cover, "Baixar capa 1:1 oficial");
                ui.checkbox(&mut self.meta_overwrite, "Sobrescrever tags existentes");
                ui.checkbox(&mut self.meta_rename_clean, "Renomear p/ Artista - Título");
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let busy = self.meta_scanning || self.meta_applying;
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(RichText::new("1. Buscar Metadados").strong())
                            .fill(Color32::from_rgb(37, 99, 235))
                            .min_size(Vec2::new(190.0, 32.0)),
                    )
                    .clicked()
                {
                    self.start_meta_scan();
                }

                let sel_count = self
                    .meta_items
                    .iter()
                    .filter(|i| i.selected && i.found.is_some())
                    .count();
                if ui
                    .add_enabled(
                        !busy && sel_count > 0,
                        egui::Button::new(
                            RichText::new(format!("2. Aplicar Selecionados ({})", sel_count))
                                .strong(),
                        )
                        .fill(Color32::from_rgb(22, 163, 74))
                        .min_size(Vec2::new(210.0, 32.0)),
                    )
                    .clicked()
                {
                    self.start_meta_apply();
                }

                if busy {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Cancelar").strong()).fill(ACCENT_RED),
                        )
                        .clicked()
                    {
                        self.meta_cancel.store(true, Ordering::Relaxed);
                    }
                    ui.spinner();
                }
            });

            if self.meta_scanning || self.meta_applying {
                let (done, total, ref name) = self.meta_progress;
                let frac = if total > 0 {
                    done as f32 / total as f32
                } else {
                    0.0
                };
                ui.add_space(4.0);
                ui.add(
                    egui::ProgressBar::new(frac)
                        .text(format!("{}/{} — {}", done, total, name)),
                );
            }
        });

        ui.add_space(8.0);

        if !self.meta_items.is_empty() {
            card_frame().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Todas").clicked() {
                        for it in &mut self.meta_items {
                            if it.found.is_some() {
                                it.selected = true;
                            }
                        }
                    }
                    if ui.button("Alta Confiança (≥70%)").clicked() {
                        for it in &mut self.meta_items {
                            it.selected = it
                                .found
                                .as_ref()
                                .map(|f| f.confidence >= 0.70 && f.source != "Arquivo")
                                .unwrap_or(false);
                        }
                    }
                    if ui.button("Nenhuma").clicked() {
                        for it in &mut self.meta_items {
                            it.selected = false;
                        }
                    }
                    ui.add_sized(
                        [200.0, 24.0],
                        egui::TextEdit::singleline(&mut self.meta_search).hint_text("Filtrar..."),
                    );
                });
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
                        || it
                            .found
                            .as_ref()
                            .map(|f| {
                                f.title.to_lowercase().contains(&q)
                                    || f.artist.to_lowercase().contains(&q)
                                    || f.album.to_lowercase().contains(&q)
                            })
                            .unwrap_or(false)
                })
                .map(|(i, _)| i)
                .collect();

            ui.columns(2, |cols| {
                let mut clicked_row = None;
                card_frame().show(&mut cols[0], |ui| {
                    TableBuilder::new(ui)
                        .striped(true)
                        .resizable(true)
                        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                        .column(Column::exact(30.0))
                        .column(Column::remainder().at_least(170.0))
                        .column(Column::exact(76.0))
                        .column(Column::exact(64.0))
                        .header(26.0, |mut h| {
                            h.col(|ui| {
                                ui.label(RichText::new("Sel").strong().color(TEXT_MUTED));
                            });
                            h.col(|ui| {
                                ui.label(
                                    RichText::new("Arquivo / Encontrado")
                                        .strong()
                                        .color(TEXT_MUTED),
                                );
                            });
                            h.col(|ui| {
                                ui.label(RichText::new("Fonte").strong().color(TEXT_MUTED));
                            });
                            h.col(|ui| {
                                ui.label(RichText::new("Ver").strong().color(TEXT_MUTED));
                            });
                        })
                        .body(|body| {
                            body.rows(40.0, visible.len(), |mut row| {
                                let idx = visible[row.index()];
                                let it = &mut self.meta_items[idx];
                                let is_sel = self.meta_selected_idx == Some(idx);
                                row.col(|ui| {
                                    ui.add_enabled(
                                        it.found.is_some(),
                                        egui::Checkbox::without_text(&mut it.selected),
                                    );
                                });
                                row.col(|ui| {
                                    ui.vertical(|ui| {
                                        let name_color = if is_sel {
                                            ACCENT_GREEN
                                        } else {
                                            TEXT_PRIMARY
                                        };
                                        ui.label(
                                            RichText::new(&it.file_name)
                                                .size(11.5)
                                                .color(name_color),
                                        )
                                        .on_hover_text(it.current.summary_badge());
                                        if let Some(ref f) = it.found {
                                            let yr = f
                                                .year
                                                .map(|y| format!(" ({})", y))
                                                .unwrap_or_default();
                                            let sub = if f.album.is_empty() {
                                                format!("{} — {}{}", f.artist, f.title, yr)
                                            } else {
                                                format!(
                                                    "{} — {} • {}{}",
                                                    f.artist, f.title, f.album, yr
                                                )
                                            };
                                            ui.label(RichText::new(sub).size(10.5).color(ACCENT_BLUE));
                                        } else {
                                            ui.label(
                                                RichText::new(it.current.summary_badge())
                                                    .size(10.5)
                                                    .color(ACCENT_AMBER),
                                            );
                                        }
                                    });
                                });
                                row.col(|ui| match (&it.apply_status, &it.found) {
                                    (Some(Ok(())), _) => pill_badge(ui, "Salvo", ACCENT_GREEN),
                                    (Some(Err(e)), _) => {
                                        pill_badge(ui, "Erro", ACCENT_RED);
                                        ui.label("").on_hover_text(e);
                                    }
                                    (None, Some(f)) => {
                                        let c = if f.confidence >= 0.80 && f.source != "Arquivo" {
                                            ACCENT_GREEN
                                        } else if f.confidence >= 0.65 && f.source != "Arquivo" {
                                            ACCENT_BLUE
                                        } else {
                                            ACCENT_AMBER
                                        };
                                        pill_badge(
                                            ui,
                                            &format!("{} {:.0}%", f.source, f.confidence * 100.0),
                                            c,
                                        );
                                    }
                                    (None, None) => pill_badge(ui, "N/D", TEXT_MUTED),
                                });
                                row.col(|ui| {
                                    if ui.button("Revisar").clicked() {
                                        clicked_row = Some(idx);
                                    }
                                });
                            });
                        });
                });
                if let Some(idx) = clicked_row {
                    self.select_meta_item(idx);
                }

                // Painel de revisão/busca manual à direita
                card_frame().show(&mut cols[1], |ui| {
                    ui.label(RichText::new("Revisar Metadados Encontrados").strong().size(15.0));
                    ui.separator();

                    if let Some(idx) = self.meta_selected_idx {
                        if let Some(item) = self.meta_items.get(idx).cloned() {
                            ui.label(RichText::new(&item.file_name).color(TEXT_MUTED).size(11.5));
                            ui.label(
                                RichText::new(item.current.summary_badge())
                                    .color(ACCENT_AMBER)
                                    .size(11.0),
                            );
                            ui.add_space(6.0);

                            // Busca manual
                            ui.label(RichText::new("Buscar manualmente (iTunes / Deezer):").size(11.5));
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [(ui.available_width() - 120.0).max(120.0), 26.0],
                                    egui::TextEdit::singleline(&mut self.meta_manual_query),
                                );
                                if ui
                                    .add_enabled(
                                        !self.meta_manual_searching,
                                        egui::Button::new("Buscar"),
                                    )
                                    .clicked()
                                {
                                    let q = self.meta_manual_query.clone();
                                    let tx = self.bg_tx.clone();
                                    self.meta_manual_searching = true;
                                    thread::spawn(move || {
                                        let result = search_metadata_for_query(&q);
                                        let _ = tx.send(BgMessage::MetaManualFetched { idx, result });
                                    });
                                }
                            });

                            ui.separator();

                            ui.label("Título:");
                            ui.text_edit_singleline(&mut self.meta_edit_title);
                            ui.label("Artista:");
                            ui.text_edit_singleline(&mut self.meta_edit_artist);
                            ui.label("Álbum:");
                            ui.text_edit_singleline(&mut self.meta_edit_album);

                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label("Ano:");
                                    ui.add_sized(
                                        [80.0, 24.0],
                                        egui::TextEdit::singleline(&mut self.meta_edit_year),
                                    );
                                });
                                ui.vertical(|ui| {
                                    ui.label("Faixa:");
                                    ui.add_sized(
                                        [60.0, 24.0],
                                        egui::TextEdit::singleline(&mut self.meta_edit_track),
                                    );
                                });
                                ui.vertical(|ui| {
                                    ui.label("Gênero:");
                                    ui.add_sized(
                                        [140.0, 24.0],
                                        egui::TextEdit::singleline(&mut self.meta_edit_genre),
                                    );
                                });
                            });

                            ui.add_space(8.0);
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Confirmar Alterações na Lista").strong(),
                                    )
                                    .fill(Color32::from_rgb(37, 99, 235)),
                                )
                                .clicked()
                            {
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
                                            if g.is_empty() {
                                                None
                                            } else {
                                                Some(g.to_string())
                                            }
                                        },
                                        track: self.meta_edit_track.trim().parse::<u32>().ok(),
                                        total_tracks: prev_total,
                                        cover_url: prev_cover,
                                        source: "Editado".into(),
                                        confidence: 1.0,
                                    });
                                    it.selected = true;
                                }
                                self.status_msg = Some((
                                    false,
                                    "Alterações salvas na fila! Clique em '2. Aplicar Selecionados' para gravar no MP3.".into(),
                                ));
                            }
                        }
                    } else {
                        ui.label(
                            RichText::new(
                                "Clique em 'Revisar' em qualquer faixa para conferir, editar os campos ou fazer uma busca manual.",
                            )
                            .color(TEXT_MUTED),
                        );
                    }
                });
            });
        } else if !self.meta_scanning {
            card_frame().show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    ui.label(
                        RichText::new(
                            "Selecione sua pasta de MP3 e clique em '1. Buscar Metadados'.",
                        )
                        .color(TEXT_MUTED)
                        .size(14.0),
                    );
                    ui.label(
                        RichText::new(
                            "Busca automaticamente Título, Artista, Álbum, Ano, Gênero, Faixa e Capa 1:1 oficial (iTunes + Deezer) preservando a data de modificação!",
                        )
                        .color(TEXT_MUTED)
                        .size(12.0),
                    );
                    ui.add_space(28.0);
                });
            });
        }
    }

    // ================= ABA 4: VERIFICAR SAÚDE =================
    fn render_health_tab(&mut self, ui: &mut egui::Ui) {
        card_frame().show(ui, |ui| {
            let label_w = 120.0;
            let btn_w = 135.0;
            let input_w = (ui.available_width() - label_w - btn_w - 20.0).max(240.0);

            ui.horizontal(|ui| {
                ui.add_sized([label_w, 30.0], egui::Label::new(RichText::new("Pasta de Áudio:").strong()));
                ui.add_sized(
                    [input_w, 30.0],
                    egui::TextEdit::singleline(&mut self.health_folder)
                        .hint_text("Selecione a pasta para verificar arquivos corrompidos"),
                );
                if ui
                    .add_sized([btn_w, 30.0], egui::Button::new("Escolher Pasta..."))
                    .clicked()
                {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        self.health_folder = folder.display().to_string();
                    }
                }
            });

            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Modo:").color(TEXT_MUTED));
                egui::ComboBox::from_id_salt("health_mode")
                    .selected_text(self.health_mode.label())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.health_mode, ScanMode::Fast, ScanMode::Fast.label());
                        ui.selectable_value(&mut self.health_mode, ScanMode::Deep, ScanMode::Deep.label());
                    });
                ui.checkbox(&mut self.health_recursive, "Incluir subpastas");

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.health_scanning {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Cancelar").strong())
                                    .fill(ACCENT_RED),
                            )
                            .clicked()
                        {
                            self.health_cancel.store(true, Ordering::Relaxed);
                        }
                        ui.spinner();
                    } else if ui
                        .add(
                            egui::Button::new(RichText::new("Escanear Pasta").strong())
                                .fill(Color32::from_rgb(37, 99, 235))
                                .min_size(Vec2::new(150.0, 30.0)),
                        )
                        .clicked()
                    {
                        self.start_health_scan();
                    }
                });
            });

            if self.health_scanning {
                let (done, total) = self.health_progress;
                let frac = if total > 0 {
                    done as f32 / total as f32
                } else {
                    0.0
                };
                ui.add(egui::ProgressBar::new(frac).text(format!("{}/{} verificados", done, total)));
            }
        });

        ui.add_space(8.0);

        if let Some(ref mut report) = self.health_report {
            card_frame().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    kpi_card(ui, "TOTAL", &report.total.to_string(), TEXT_PRIMARY);
                    kpi_card(ui, "ÍNTEGROS", &report.ok_count.to_string(), ACCENT_GREEN);
                    kpi_card(ui, "AVISOS", &report.warning_count.to_string(), ACCENT_AMBER);
                    kpi_card(ui, "CORROMPIDOS", &report.corrupted_count.to_string(), ACCENT_RED);
                    kpi_card(ui, "DUPLICADOS", &report.duplicate_count.to_string(), ACCENT_BLUE);
                });

                ui.add_space(6.0);

                ui.horizontal_wrapped(|ui| {
                    ui.add_sized(
                        [180.0, 24.0],
                        egui::TextEdit::singleline(&mut self.health_search).hint_text("Filtrar..."),
                    );
                    ui.selectable_value(&mut self.health_filter, HealthFilter::All, "Todos");
                    ui.selectable_value(
                        &mut self.health_filter,
                        HealthFilter::Corrupted,
                        "Corrompidos",
                    );
                    ui.selectable_value(&mut self.health_filter, HealthFilter::Warning, "Avisos");
                    ui.selectable_value(
                        &mut self.health_filter,
                        HealthFilter::Duplicates,
                        "Duplicados",
                    );
                    ui.selectable_value(&mut self.health_filter, HealthFilter::Ok, "Íntegros");
                });

                ui.horizontal_wrapped(|ui| {
                    let corrupted_paths: Vec<PathBuf> = report
                        .entries
                        .iter()
                        .filter(|e| e.status == HealthStatus::Corrupted)
                        .map(|e| e.path.clone())
                        .collect();
                    let selected_paths: Vec<PathBuf> = report
                        .entries
                        .iter()
                        .filter(|e| e.selected)
                        .map(|e| e.path.clone())
                        .collect();

                    if ui
                        .add_enabled(
                            !corrupted_paths.is_empty(),
                            egui::Button::new(format!(
                                "Mover {} Corrompidos p/ _Corrompidos",
                                corrupted_paths.len()
                            )),
                        )
                        .clicked()
                    {
                        let base = report.folder.clone();
                        let tx = self.bg_tx.clone();
                        thread::spawn(move || {
                            let (m, e) = quarantine_files(&corrupted_paths, &base);
                            let _ = tx.send(BgMessage::HealthActionDone {
                                message: format!("{} movidos para _Corrompidos ({} erros).", m, e),
                                is_err: e > 0,
                            });
                        });
                        report.entries.retain(|e| e.status != HealthStatus::Corrupted);
                        report.corrupted_count = 0;
                        report.total = report.entries.len();
                    }

                    if !self.health_confirm_delete {
                        if ui
                            .add_enabled(
                                !selected_paths.is_empty(),
                                egui::Button::new(format!("Excluir Selecionados ({})", selected_paths.len())),
                            )
                            .clicked()
                        {
                            self.health_confirm_delete = true;
                        }
                    } else {
                        if ui
                            .add(egui::Button::new(RichText::new("Confirmar Exclusão!").strong()).fill(ACCENT_RED))
                            .clicked()
                        {
                            let tx = self.bg_tx.clone();
                            let to_del = selected_paths.clone();
                            thread::spawn(move || {
                                let (d, e) = delete_files(&to_del);
                                let _ = tx.send(BgMessage::HealthActionDone {
                                    message: format!("{} excluídos permanentemente ({} erros).", d, e),
                                    is_err: e > 0,
                                });
                            });
                            report.entries.retain(|e| !e.selected);
                            report.total = report.entries.len();
                            self.health_confirm_delete = false;
                        }
                        if ui.button("Cancelar").clicked() {
                            self.health_confirm_delete = false;
                        }
                    }

                    if ui.button("Exportar Relatório .txt").clicked() {
                        if let Some(save_path) = rfd::FileDialog::new()
                            .set_file_name("relatorio_saude_mp3.txt")
                            .save_file()
                        {
                            match export_report_txt(report, &save_path) {
                                Ok(()) => {
                                    self.status_msg = Some((
                                        false,
                                        format!("Relatório salvo em {}", save_path.display()),
                                    ));
                                }
                                Err(e) => {
                                    self.status_msg = Some((true, e));
                                }
                            }
                        }
                    }
                });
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

            card_frame().show(ui, |ui| {
                TableBuilder::new(ui)
                    .striped(true)
                    .resizable(true)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .column(Column::exact(32.0))
                    .column(Column::remainder().at_least(210.0))
                    .column(Column::exact(80.0))
                    .column(Column::exact(92.0))
                    .column(Column::exact(105.0))
                    .column(Column::remainder().at_least(180.0))
                    .header(26.0, |mut h| {
                        h.col(|ui| {
                            ui.label(RichText::new("Sel").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Arquivo").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Tamanho").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Bitrate").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Status").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Detalhes").strong().color(TEXT_MUTED));
                        });
                    })
                    .body(|body| {
                        body.rows(26.0, visible.len(), |mut row| {
                            let idx = visible[row.index()];
                            let e = &mut report.entries[idx];
                            row.col(|ui| {
                                ui.checkbox(&mut e.selected, "");
                            });
                            row.col(|ui| {
                                ui.label(&e.file_name)
                                    .on_hover_text(e.path.display().to_string());
                            });
                            row.col(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{:.1} MB",
                                        e.size_bytes as f64 / (1024.0 * 1024.0)
                                    ))
                                    .color(TEXT_MUTED),
                                );
                            });
                            row.col(|ui| {
                                let txt = e
                                    .bitrate_kbps
                                    .map(|b| format!("{} kbps", b))
                                    .unwrap_or_else(|| "-".into());
                                ui.label(RichText::new(txt).color(TEXT_MUTED));
                            });
                            row.col(|ui| match e.status {
                                HealthStatus::Ok => pill_badge(ui, "Íntegro", ACCENT_GREEN),
                                HealthStatus::Warning => pill_badge(ui, "Aviso", ACCENT_AMBER),
                                HealthStatus::Corrupted => pill_badge(ui, "Corrompido", ACCENT_RED),
                            });
                            row.col(|ui| {
                                let detail = if e.issues.is_empty() {
                                    "Sem problemas".to_string()
                                } else {
                                    e.issues.join(" • ")
                                };
                                ui.label(RichText::new(&detail).color(TEXT_MUTED))
                                    .on_hover_text(detail);
                            });
                        });
                    });
            });
        }
    }

    // ================= ABA 4: BIBLIOTECA & TAGS =================
    fn render_library_tab(&mut self, ui: &mut egui::Ui) {
        card_frame().show(ui, |ui| {
            let label_w = 120.0;
            let btn_w = 145.0;
            let input_w = (ui.available_width() - label_w - btn_w - 20.0).max(240.0);

            ui.horizontal(|ui| {
                ui.add_sized([label_w, 30.0], egui::Label::new(RichText::new("Pasta MP3:").strong()));
                ui.add_sized(
                    [input_w, 30.0],
                    egui::TextEdit::singleline(&mut self.lib_folder),
                );
                if ui
                    .add_sized([btn_w, 30.0], egui::Button::new("Escolher & Carregar"))
                    .clicked()
                {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        self.lib_folder = folder.display().to_string();
                        self.start_library_load();
                    }
                }
            });

            let rect_covers: Vec<PathBuf> = self
                .lib_entries
                .iter()
                .filter(|e| e.cover_dims.is_some() && !e.cover_is_square)
                .map(|e| e.path.clone())
                .collect();
            let cleanable: Vec<(PathBuf, String)> = self
                .lib_entries
                .iter()
                .filter_map(|e| {
                    e.suggested_clean_name
                        .clone()
                        .map(|n| (e.path.clone(), n))
                })
                .collect();

            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !self.lib_loading,
                        egui::Button::new("Recarregar"),
                    )
                    .clicked()
                {
                    self.start_library_load();
                }

                if ui
                    .add_enabled(
                        !rect_covers.is_empty(),
                        egui::Button::new(format!(
                            "Recortar Capas p/ 1:1 ({})",
                            rect_covers.len()
                        )),
                    )
                    .clicked()
                {
                    let tx = self.bg_tx.clone();
                    thread::spawn(move || {
                        let (u, e) = batch_square_crop_covers(&rect_covers);
                        let _ = tx.send(BgMessage::LibraryBatchDone {
                            message: format!("{} capas recortadas para 1:1 ({} erros).", u, e),
                            is_err: e > 0,
                            reload: true,
                        });
                    });
                }

                if ui
                    .add_enabled(
                        !cleanable.is_empty(),
                        egui::Button::new(format!("Limpar Nomes ({})", cleanable.len())),
                    )
                    .clicked()
                {
                    let tx = self.bg_tx.clone();
                    thread::spawn(move || {
                        let (r, s) = batch_clean_filenames(&cleanable);
                        let _ = tx.send(BgMessage::LibraryBatchDone {
                            message: format!("{} arquivos renomeados ({} ignorados).", r, s),
                            is_err: false,
                            reload: true,
                        });
                    });
                }

                ui.add_sized(
                    [200.0, 24.0],
                    egui::TextEdit::singleline(&mut self.lib_search).hint_text("Filtrar MP3..."),
                );

                if self.lib_loading {
                    ui.spinner();
                }
            });
        });

        ui.add_space(8.0);

        let q = self.lib_search.trim().to_lowercase();
        let visible: Vec<usize> = self
            .lib_entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                q.is_empty()
                    || e.file_name.to_lowercase().contains(&q)
                    || e.title.to_lowercase().contains(&q)
                    || e.artist.to_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect();

        ui.columns(2, |cols| {
            // Lista à esquerda
            let mut clicked_idx = None;
            card_frame().show(&mut cols[0], |ui| {
                TableBuilder::new(ui)
                    .striped(true)
                    .resizable(true)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .column(Column::remainder().at_least(180.0))
                    .column(Column::exact(84.0))
                    .column(Column::exact(70.0))
                    .header(26.0, |mut h| {
                        h.col(|ui| {
                            ui.label(RichText::new("Arquivo / Título").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Capa").strong().color(TEXT_MUTED));
                        });
                        h.col(|ui| {
                            ui.label(RichText::new("Ação").strong().color(TEXT_MUTED));
                        });
                    })
                    .body(|body| {
                        body.rows(28.0, visible.len(), |mut row| {
                            let idx = visible[row.index()];
                            let e = &self.lib_entries[idx];
                            let is_sel = self.lib_selected == Some(idx);
                            row.col(|ui| {
                                let txt = if e.title.is_empty() {
                                    e.file_name.clone()
                                } else {
                                    format!("{} — {}", e.title, e.artist)
                                };
                                ui.label(
                                    RichText::new(txt).color(if is_sel {
                                        ACCENT_GREEN
                                    } else {
                                        TEXT_PRIMARY
                                    }),
                                )
                                .on_hover_text(&e.file_name);
                            });
                            row.col(|ui| match e.cover_dims {
                                Some((w, h)) if e.cover_is_square => {
                                    pill_badge(ui, &format!("{}x{}", w, h), ACCENT_GREEN);
                                }
                                Some((w, h)) => {
                                    pill_badge(ui, &format!("{}x{}", w, h), ACCENT_AMBER);
                                }
                                None => {
                                    pill_badge(ui, "Sem", ACCENT_RED);
                                }
                            });
                            row.col(|ui| {
                                if ui.button("Editar").clicked() {
                                    clicked_idx = Some(idx);
                                }
                            });
                        });
                    });
            });
            if let Some(idx) = clicked_idx {
                self.select_lib_entry(idx);
            }

            // Editor à direita
            card_frame().show(&mut cols[1], |ui| {
                ui.label(RichText::new("Editor Rápido ID3v2.3").strong().size(15.0));
                ui.separator();

                if let Some(sel_idx) = self.lib_selected {
                    if let Some(entry) = self.lib_entries.get(sel_idx).cloned() {
                        ui.label(RichText::new(&entry.file_name).color(TEXT_MUTED).size(11.5));
                        ui.add_space(6.0);

                        ui.label("Título:");
                        ui.text_edit_singleline(&mut self.edit_title);

                        ui.label("Artista:");
                        ui.text_edit_singleline(&mut self.edit_artist);

                        ui.label("Álbum:");
                        ui.text_edit_singleline(&mut self.edit_album);

                        ui.label("Nº da Faixa:");
                        ui.text_edit_singleline(&mut self.edit_track);

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button("Trocar Capa (recorta 1:1)...").clicked() {
                                if let Some(img_path) = rfd::FileDialog::new()
                                    .add_filter("Imagens", &["jpg", "jpeg", "png", "webp"])
                                    .pick_file()
                                {
                                    self.edit_cover_path = Some(img_path);
                                }
                            }
                            if let Some(ref p) = self.edit_cover_path {
                                pill_badge(
                                    ui,
                                    p.file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("imagem"),
                                    ACCENT_BLUE,
                                );
                            }
                        });

                        ui.add_space(10.0);
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Salvar Tags ID3v2.3").strong())
                                    .fill(Color32::from_rgb(22, 163, 74))
                                    .min_size(Vec2::new(180.0, 32.0)),
                            )
                            .clicked()
                        {
                            let path = entry.path.clone();
                            let title = self.edit_title.clone();
                            let artist = self.edit_artist.clone();
                            let album = self.edit_album.clone();
                            let track = self.edit_track.trim().parse::<u32>().ok();
                            let cover = self.edit_cover_path.clone();
                            let tx = self.bg_tx.clone();
                            thread::spawn(move || {
                                let res = save_single_tag(
                                    &path,
                                    &title,
                                    &artist,
                                    &album,
                                    track,
                                    cover.as_deref(),
                                );
                                match res {
                                    Ok(()) => {
                                        let _ = tx.send(BgMessage::LibraryBatchDone {
                                            message: "Tags salvas em ID3v2.3 com sucesso!".into(),
                                            is_err: false,
                                            reload: true,
                                        });
                                    }
                                    Err(e) => {
                                        let _ = tx.send(BgMessage::LibraryBatchDone {
                                            message: e,
                                            is_err: true,
                                            reload: false,
                                        });
                                    }
                                }
                            });
                        }
                    }
                } else {
                    ui.label(
                        RichText::new("Selecione um arquivo MP3 à esquerda e clique em Editar.")
                            .color(TEXT_MUTED),
                    );
                }
            });
        });
    }
}

impl eframe::App for AppState {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events(ctx);

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG_MAIN).inner_margin(egui::Margin::same(14.0)))
            .show(ctx, |ui| {
                self.render_header(ui);
                self.render_status_banner(ui);
                ui.add_space(8.0);

                match self.tab {
                    ActiveTab::Download => self.render_download_tab(ui),
                    ActiveTab::Organize => self.render_organize_tab(ui),
                    ActiveTab::Metadata => self.render_metadata_tab(ui),
                    ActiveTab::Health => self.render_health_tab(ui),
                    ActiveTab::Library => self.render_library_tab(ui),
                }
            });
    }
}

fn load_app_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icon.png");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1140.0, 760.0])
        .with_min_inner_size([860.0, 580.0]);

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
        Box::new(|cc| {
            apply_modern_theme(&cc.egui_ctx);
            Ok(Box::new(AppState::new()))
        }),
    )
}
