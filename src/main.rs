#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod matcher;
mod youtube;
mod ytdlp;

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use eframe::egui::{self, Color32, RichText, Rounding, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};

use matcher::{
    analyze_matches, apply_timestamps, scan_audio_folder, AnalysisResult, LocalAudioFile,
    SpacingMode,
};
use youtube::{fetch_playlist_smart, FetchEngine, PlaylistResult};
use ytdlp::YtDlpStatus;

const BG_MAIN: Color32 = Color32::from_rgb(16, 18, 24);
const BG_CARD: Color32 = Color32::from_rgb(24, 27, 35);
const BG_ELEVATED: Color32 = Color32::from_rgb(32, 36, 48);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(44, 50, 64);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(240, 244, 250);
const TEXT_MUTED: Color32 = Color32::from_rgb(148, 163, 184);
const ACCENT_GREEN: Color32 = Color32::from_rgb(34, 197, 94);
const ACCENT_BLUE: Color32 = Color32::from_rgb(56, 189, 248);
const ACCENT_AMBER: Color32 = Color32::from_rgb(245, 158, 11);
const ACCENT_RED: Color32 = Color32::from_rgb(239, 68, 68);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FilterMode {
    All,
    MatchedOnly,
    UnmatchedOnly,
}

struct FetchPayload {
    playlist: PlaylistResult,
    files: Vec<LocalAudioFile>,
    engine: FetchEngine,
}

struct AppState {
    playlist_url: String,
    folder_path: String,
    cutoff: f64,
    spacing: SpacingMode,
    reverse_order: bool,
    force_ytdlp: bool,
    filter: FilterMode,
    search_query: String,

    is_loading: bool,
    rx_fetch: Option<Receiver<Result<FetchPayload, String>>>,

    is_updating_engine: bool,
    rx_engine: Option<Receiver<Result<YtDlpStatus, String>>>,
    ytdlp_status: YtDlpStatus,

    playlist_cache: Option<PlaylistResult>,
    files_cache: Option<Vec<LocalAudioFile>>,
    engine_used: Option<FetchEngine>,
    analysis: Option<AnalysisResult>,

    status_msg: Option<(bool, String)>,
}

impl AppState {
    fn new() -> Self {
        let mut state = Self {
            playlist_url: String::new(),
            folder_path: String::new(),
            cutoff: 0.60,
            spacing: SpacingMode::Days,
            reverse_order: false,
            force_ytdlp: false,
            filter: FilterMode::All,
            search_query: String::new(),
            is_loading: false,
            rx_fetch: None,
            is_updating_engine: false,
            rx_engine: None,
            ytdlp_status: ytdlp::get_status(),
            playlist_cache: None,
            files_cache: None,
            engine_used: None,
            analysis: None,
            status_msg: None,
        };
        // Auto-renovação silenciosa do yt-dlp ao abrir (se não existir ou >24h)
        state.start_engine_update(false);
        state
    }

    fn start_engine_update(&mut self, force: bool) {
        if self.is_updating_engine {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.rx_engine = Some(rx);
        self.is_updating_engine = true;
        if force {
            self.status_msg = Some((false, "Atualizando motor yt-dlp para a versão mais recente...".into()));
        }
        thread::spawn(move || {
            let res = ytdlp::ensure_or_update(force);
            let _ = tx.send(res);
        });
    }

    fn start_analysis(&mut self) {
        let url = self.playlist_url.trim().to_string();
        let folder = self.folder_path.trim().to_string();

        if url.is_empty() {
            self.status_msg = Some((true, "Cole o link da playlist do YouTube ou YouTube Music.".into()));
            return;
        }
        if folder.is_empty() {
            self.status_msg = Some((true, "Selecione a pasta com os arquivos MP3.".into()));
            return;
        }

        let path = PathBuf::from(&folder);
        if !path.is_dir() {
            self.status_msg = Some((true, "A pasta selecionada não existe.".into()));
            return;
        }

        let force_ytdlp = self.force_ytdlp;
        let (tx, rx) = mpsc::channel();
        self.rx_fetch = Some(rx);
        self.is_loading = true;
        self.status_msg = Some((false, "Buscando playlist no YouTube e analisando pasta...".into()));

        thread::spawn(move || {
            let res = (|| -> Result<FetchPayload, String> {
                let (playlist, engine) = fetch_playlist_smart(&url, force_ytdlp)?;
                let files = scan_audio_folder(&path)?;
                Ok(FetchPayload {
                    playlist,
                    files,
                    engine,
                })
            })();
            let _ = tx.send(res);
        });
    }

    fn recompute_analysis(&mut self) {
        if let (Some(pl), Some(files)) = (&self.playlist_cache, &self.files_cache) {
            self.analysis = Some(analyze_matches(
                &pl.tracks,
                files,
                self.cutoff,
                self.spacing,
                self.reverse_order,
            ));
        }
    }

    fn apply_sync(&mut self) {
        if let Some(ref mut analysis) = self.analysis {
            let (adj, ign, err) = apply_timestamps(&mut analysis.rows);
            if err == 0 {
                self.status_msg = Some((
                    false,
                    format!(
                        "Sincronização concluída! {} músicas ajustadas | {} ignoradas.",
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
    }
}

fn apply_modern_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_MAIN;
    visuals.panel_fill = BG_MAIN;
    visuals.extreme_bg_color = Color32::from_rgb(12, 14, 19);
    visuals.faint_bg_color = BG_CARD;

    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.noninteractive.rounding = Rounding::same(8.0);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.inactive.rounding = Rounding::same(8.0);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(42, 48, 64);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT_BLUE);
    visuals.widgets.hovered.rounding = Rounding::same(8.0);

    visuals.widgets.active.bg_fill = Color32::from_rgb(50, 58, 76);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT_GREEN);
    visuals.widgets.active.rounding = Rounding::same(8.0);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(34, 197, 94, 55);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT_GREEN);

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
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .rounding(Rounding::same(10.0))
        .inner_margin(egui::Margin::same(14.0))
}

fn kpi_card(ui: &mut egui::Ui, label: &str, value: &str, accent: Color32) {
    egui::Frame::none()
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .rounding(Rounding::same(8.0))
        .inner_margin(egui::Margin::symmetric(12.0, 8.0))
        .show(ui, |ui| {
            ui.set_min_width(120.0);
            ui.label(RichText::new(label).size(11.0).color(TEXT_MUTED));
            ui.label(RichText::new(value).size(20.0).strong().color(accent));
        });
}

fn pill_badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 32);
    egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 90),
        ))
        .rounding(Rounding::same(12.0))
        .inner_margin(egui::Margin::symmetric(8.0, 2.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.5).strong().color(color));
        });
}

impl eframe::App for AppState {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Verifica retorno da busca de playlist
        if let Some(rx) = &self.rx_fetch {
            if let Ok(result) = rx.try_recv() {
                self.is_loading = false;
                self.rx_fetch = None;
                match result {
                    Ok(payload) => {
                        self.engine_used = Some(payload.engine);
                        self.playlist_cache = Some(payload.playlist);
                        self.files_cache = Some(payload.files);
                        self.ytdlp_status = ytdlp::get_status();
                        self.recompute_analysis();
                        if let Some(ref a) = self.analysis {
                            self.status_msg = Some((
                                false,
                                format!(
                                    "Análise concluída via {}: {}/{} músicas correspondidas.",
                                    payload.engine.label(),
                                    a.summary.matched_count,
                                    a.summary.total_yt
                                ),
                            ));
                        }
                    }
                    Err(e) => {
                        self.status_msg = Some((true, e));
                    }
                }
            } else {
                ctx.request_repaint();
            }
        }

        // Verifica retorno da atualização do yt-dlp
        if let Some(rx) = &self.rx_engine {
            if let Ok(result) = rx.try_recv() {
                self.is_updating_engine = false;
                self.rx_engine = None;
                match result {
                    Ok(status) => {
                        let ver = status.version.clone().unwrap_or_else(|| "instalado".into());
                        self.ytdlp_status = status;
                        if self
                            .status_msg
                            .as_ref()
                            .map(|(_, m)| m.contains("Atualizando motor"))
                            .unwrap_or(false)
                        {
                            self.status_msg = Some((
                                false,
                                format!("Motor yt-dlp atualizado com sucesso ({}).", ver),
                            ));
                        }
                    }
                    Err(e) => {
                        if self
                            .status_msg
                            .as_ref()
                            .map(|(_, m)| m.contains("Atualizando motor"))
                            .unwrap_or(false)
                        {
                            self.status_msg =
                                Some((true, format!("Erro ao atualizar yt-dlp: {}", e)));
                        }
                    }
                }
            } else {
                ctx.request_repaint();
            }
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG_MAIN).inner_margin(egui::Margin::same(16.0)))
            .show(ctx, |ui| {
                // Header superior
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("Organizador de MP3")
                                .size(22.0)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.label(
                            RichText::new(
                                "Sincronize a ordem dos seus arquivos locais com playlists do YouTube / YouTube Music",
                            )
                            .size(12.5)
                            .color(TEXT_MUTED),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn = ui.add_enabled(
                            !self.is_updating_engine,
                            egui::Button::new("Atualizar Motor"),
                        );
                        if btn.clicked() {
                            self.start_engine_update(true);
                        }

                        if self.is_updating_engine {
                            ui.spinner();
                            pill_badge(ui, "Atualizando yt-dlp...", ACCENT_BLUE);
                        } else if let Some(ref ver) = self.ytdlp_status.version {
                            pill_badge(ui, &format!("yt-dlp {}", ver), ACCENT_GREEN);
                        } else {
                            pill_badge(ui, "Motor Nativo", ACCENT_BLUE);
                        }
                    });
                });

                ui.add_space(10.0);

                // Card de entrada e configurações
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());

                    let card_w = ui.available_width();
                    let label_w = 130.0_f32;
                    let btn_w = 130.0_f32;
                    let input_w = (card_w - label_w - btn_w - 20.0).max(260.0);

                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [label_w, 32.0],
                            egui::Label::new(RichText::new("Playlist YouTube:").strong()),
                        );
                        ui.add_sized(
                            [input_w, 32.0],
                            egui::TextEdit::singleline(&mut self.playlist_url)
                                .hint_text("https://www.youtube.com/playlist?list=... ou music.youtube.com/..."),
                        );
                        if ui
                            .add_sized([btn_w, 32.0], egui::Button::new("Limpar"))
                            .clicked()
                        {
                            self.playlist_url.clear();
                        }
                    });

                    ui.add_space(4.0);

                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [label_w, 32.0],
                            egui::Label::new(RichText::new("Pasta de Músicas:").strong()),
                        );
                        ui.add_sized(
                            [input_w, 32.0],
                            egui::TextEdit::singleline(&mut self.folder_path)
                                .hint_text("Selecione a pasta com .mp3, .m4a, .flac, .ogg..."),
                        );
                        if ui
                            .add_sized([btn_w, 32.0], egui::Button::new("Escolher Pasta..."))
                            .clicked()
                        {
                            if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                self.folder_path = folder.display().to_string();
                            }
                        }
                    });

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);

                    // Opções
                    let mut changed = false;
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Sensibilidade:").color(TEXT_MUTED));
                        if ui
                            .add(
                                egui::Slider::new(&mut self.cutoff, 0.40..=0.90)
                                    .step_by(0.05)
                                    .fixed_decimals(2),
                            )
                            .changed()
                        {
                            changed = true;
                        }

                        ui.separator();
                        ui.label(RichText::new("Intervalo:").color(TEXT_MUTED));
                        egui::ComboBox::from_id_salt("spacing_combo")
                            .selected_text(match self.spacing {
                                SpacingMode::Days => "Dias (padrão)",
                                SpacingMode::Hours => "Horas",
                                SpacingMode::Seconds => "Segundos (5s)",
                            })
                            .show_ui(ui, |ui| {
                                if ui.selectable_value(&mut self.spacing, SpacingMode::Days, "Dias (padrão)").changed() {
                                    changed = true;
                                }
                                if ui.selectable_value(&mut self.spacing, SpacingMode::Hours, "Horas").changed() {
                                    changed = true;
                                }
                                if ui.selectable_value(&mut self.spacing, SpacingMode::Seconds, "Segundos (5s)").changed() {
                                    changed = true;
                                }
                            });

                        ui.separator();
                        if ui.checkbox(&mut self.reverse_order, "Inverter ordem").changed() {
                            changed = true;
                        }

                        ui.separator();
                        ui.checkbox(&mut self.force_ytdlp, "Usar yt-dlp direto")
                            .on_hover_text("Usa o yt-dlp diretamente em vez do motor nativo (útil se o YouTube mudar o layout).");
                    });

                    if changed {
                        self.recompute_analysis();
                    }

                    ui.add_space(8.0);

                    // Botões principais
                    ui.horizontal(|ui| {
                        let analyze_btn = ui.add_enabled(
                            !self.is_loading,
                            egui::Button::new(RichText::new("1. Analisar Playlist & Pasta").strong())
                                .fill(Color32::from_rgb(37, 99, 235))
                                .min_size(Vec2::new(210.0, 34.0)),
                        );
                        if analyze_btn.clicked() {
                            self.start_analysis();
                        }

                        let can_sync = !self.is_loading
                            && self
                                .analysis
                                .as_ref()
                                .map(|a| a.summary.matched_count > 0)
                                .unwrap_or(false);

                        let sync_btn = ui.add_enabled(
                            can_sync,
                            egui::Button::new(RichText::new("2. Sincronizar Datas").strong())
                                .fill(Color32::from_rgb(22, 163, 74))
                                .min_size(Vec2::new(190.0, 34.0)),
                        );
                        if sync_btn.clicked() {
                            self.apply_sync();
                        }

                        if self.is_loading {
                            ui.spinner();
                            ui.label(RichText::new("Processando...").color(ACCENT_BLUE));
                        }
                    });
                });

                // Banner de status
                if let Some((is_err, msg)) = &self.status_msg {
                    ui.add_space(6.0);
                    let color = if *is_err { ACCENT_RED } else { ACCENT_GREEN };
                    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 24);
                    egui::Frame::none()
                        .fill(bg)
                        .stroke(Stroke::new(
                            1.0,
                            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 80),
                        ))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(12.0, 7.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(msg).color(color));
                        });
                }

                ui.add_space(8.0);

                // Área de resultados
                if let Some(ref analysis) = self.analysis {
                    let s = &analysis.summary;
                    let pl_title = self
                        .playlist_cache
                        .as_ref()
                        .map(|p| p.playlist_title.as_str())
                        .unwrap_or("");

                    // KPIs + Padrões
                    card_frame().show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            kpi_card(ui, "MÚSICAS NO YOUTUBE", &s.total_yt.to_string(), TEXT_PRIMARY);
                            kpi_card(ui, "ARQUIVOS NA PASTA", &s.total_files.to_string(), ACCENT_BLUE);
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

                        ui.add_space(8.0);

                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(format!("Playlist: {}", pl_title)).strong());
                            ui.separator();
                            ui.label(
                                RichText::new(format!("Padrão YT: {}", s.yt_pattern))
                                    .color(TEXT_MUTED),
                            );
                            ui.separator();
                            ui.label(
                                RichText::new(format!("Padrão Pasta: {}", s.folder_pattern))
                                    .color(TEXT_MUTED),
                            );
                            if let Some(eng) = self.engine_used {
                                ui.separator();
                                ui.label(RichText::new(eng.label()).color(ACCENT_BLUE));
                            }
                        });

                        ui.add_space(6.0);

                        ui.horizontal_wrapped(|ui| {
                            ui.add_sized(
                                [220.0, 26.0],
                                egui::TextEdit::singleline(&mut self.search_query)
                                    .hint_text("Filtrar por nome..."),
                            );

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.selectable_value(
                                    &mut self.filter,
                                    FilterMode::UnmatchedOnly,
                                    "Não encontradas",
                                );
                                ui.selectable_value(
                                    &mut self.filter,
                                    FilterMode::MatchedOnly,
                                    "Encontradas",
                                );
                                ui.selectable_value(&mut self.filter, FilterMode::All, "Todas");
                            });
                        });
                    });

                    ui.add_space(8.0);

                    let q = self.search_query.trim().to_lowercase();
                    let filtered_rows: Vec<&matcher::MatchRow> = analysis
                        .rows
                        .iter()
                        .filter(|r| match self.filter {
                            FilterMode::All => true,
                            FilterMode::MatchedOnly => r.matched_file.is_some(),
                            FilterMode::UnmatchedOnly => r.matched_file.is_none(),
                        })
                        .filter(|r| {
                            if q.is_empty() {
                                true
                            } else {
                                r.yt_title.to_lowercase().contains(&q)
                                    || r.matched_file
                                        .as_ref()
                                        .map(|f| f.file_name.to_lowercase().contains(&q))
                                        .unwrap_or(false)
                            }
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
                            .column(Column::exact(72.0))
                            .column(Column::exact(126.0))
                            .column(Column::exact(96.0))
                            .header(26.0, |mut header| {
                                header.col(|ui| {
                                    ui.label(RichText::new("#").strong().color(TEXT_MUTED));
                                });
                                header.col(|ui| {
                                    ui.label(
                                        RichText::new("Música (YouTube)").strong().color(TEXT_MUTED),
                                    );
                                });
                                header.col(|ui| {
                                    ui.label(
                                        RichText::new("Arquivo Local").strong().color(TEXT_MUTED),
                                    );
                                });
                                header.col(|ui| {
                                    ui.label(RichText::new("Match").strong().color(TEXT_MUTED));
                                });
                                header.col(|ui| {
                                    ui.label(RichText::new("Nova Data").strong().color(TEXT_MUTED));
                                });
                                header.col(|ui| {
                                    ui.label(RichText::new("Status").strong().color(TEXT_MUTED));
                                });
                            })
                            .body(|body| {
                                body.rows(26.0, filtered_rows.len(), |mut row| {
                                    let r = filtered_rows[row.index()];
                                    row.col(|ui| {
                                        ui.label(
                                            RichText::new(r.playlist_index.to_string())
                                                .color(TEXT_MUTED),
                                        );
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
                                            ui.label(
                                                RichText::new("não encontrado").color(ACCENT_RED),
                                            );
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
        .with_inner_size([1040.0, 700.0])
        .with_min_inner_size([780.0, 520.0]);

    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Organizador de MP3",
        options,
        Box::new(|cc| {
            apply_modern_theme(&cc.egui_ctx);
            Ok(Box::new(AppState::new()))
        }),
    )
}
