use regex::Regex;
use reqwest::blocking::Client;
use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub struct PlaylistTrack {
    pub index: usize,
    pub title: String,
    pub artist: String,
}

#[derive(Debug, Clone)]
pub struct PlaylistResult {
    pub playlist_title: String,
    pub tracks: Vec<PlaylistTrack>,
}

/// Extrai o ID da playlist a partir de uma URL do YouTube, YouTube Music ou ID direto.
pub fn extract_playlist_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Se já for um ID direto (ex: PL..., OLAK..., RD...)
    if !trimmed.contains('/') && !trimmed.contains('?') && !trimmed.contains(' ') {
        return Some(trimmed.to_string());
    }

    let re = Regex::new(r"[?&]list=([A-Za-z0-9_-]+)").ok()?;
    re.captures(trimmed)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchEngine {
    Native,
    YtDlpFallback,
    YtDlpDirect,
}

impl FetchEngine {
    pub fn label(self) -> &'static str {
        match self {
            FetchEngine::Native => "Motor Nativo (Rápido)",
            FetchEngine::YtDlpFallback => "yt-dlp (Auto-recuperação)",
            FetchEngine::YtDlpDirect => "yt-dlp (Direto)",
        }
    }
}

/// Busca inteligente: tenta o motor nativo rápido; se falhar (ou se `force_ytdlp` estiver ativo),
/// usa automaticamente o `yt-dlp` com auto-atualização.
pub fn fetch_playlist_smart(
    url_or_id: &str,
    force_ytdlp: bool,
) -> Result<(PlaylistResult, FetchEngine), String> {
    let normalized_url = if let Some(id) = extract_playlist_id(url_or_id) {
        format!("https://www.youtube.com/playlist?list={}", id)
    } else {
        url_or_id.trim().to_string()
    };

    if force_ytdlp {
        let res = crate::ytdlp::fetch_playlist_via_ytdlp(&normalized_url)?;
        return Ok((res, FetchEngine::YtDlpDirect));
    }

    match fetch_playlist(url_or_id) {
        Ok(res) => Ok((res, FetchEngine::Native)),
        Err(native_err) => {
            match crate::ytdlp::fetch_playlist_via_ytdlp(&normalized_url) {
                Ok(res) => Ok((res, FetchEngine::YtDlpFallback)),
                Err(ytdlp_err) => Err(format!(
                    "Motor nativo falhou ({}) e o fallback yt-dlp também falhou ({}).",
                    native_err, ytdlp_err
                )),
            }
        }
    }
}

/// Busca todas as faixas de uma playlist pública/não-listada do YouTube ou YouTube Music.
pub fn fetch_playlist(url_or_id: &str) -> Result<PlaylistResult, String> {
    let list_id = extract_playlist_id(url_or_id)
        .ok_or_else(|| "URL ou ID de playlist inválido. Use um link com ?list=...".to_string())?;

    let url = format!("https://www.youtube.com/playlist?list={}", list_id);

    let client = Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .build()
        .map_err(|e| format!("Erro ao criar cliente HTTP: {}", e))?;

    let html = client
        .get(&url)
        .header("Accept-Language", "en-US,en;q=0.9,pt-BR;q=0.8")
        .send()
        .map_err(|e| format!("Erro ao acessar YouTube: {}", e))?
        .text()
        .map_err(|e| format!("Erro ao ler resposta do YouTube: {}", e))?;

    let re_data = Regex::new(r"var ytInitialData = (\{.*?\});</script>")
        .map_err(|e| format!("Erro interno regex: {}", e))?;
    let json_str = re_data
        .captures(&html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str())
        .ok_or_else(|| {
            "Não foi possível extrair dados da playlist. Verifique se a playlist é pública ou não-listada."
                .to_string()
        })?;

    let initial_data: Value = serde_json::from_str(json_str)
        .map_err(|e| format!("Erro ao interpretar JSON do YouTube: {}", e))?;

    let playlist_title = extract_playlist_title(&initial_data).unwrap_or_else(|| list_id.clone());

    let re_key = Regex::new(r#""INNERTUBE_API_KEY":"([^"]+)""#).ok();
    let api_key = re_key
        .and_then(|re| re.captures(&html))
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string());

    let mut tracks = Vec::new();
    let mut continuation = None;
    extract_items_recursive(&initial_data, &mut tracks, &mut continuation);

    // Paginação via Innertube /youtubei/v1/browse para playlists com >100 músicas
    let mut pages = 0;
    while let (Some(tok), Some(key)) = (continuation.take(), api_key.as_ref()) {
        pages += 1;
        if pages > 50 {
            break; // limite de segurança (~5000 músicas)
        }
        let browse_url = format!("https://www.youtube.com/youtubei/v1/browse?key={}", key);
        let body = json!({
            "context": {
                "client": {
                    "clientName": "WEB",
                    "clientVersion": "2.20260101.00.00"
                }
            },
            "continuation": tok
        });

        let resp = client
            .post(&browse_url)
            .json(&body)
            .send()
            .map_err(|e| format!("Erro ao paginar playlist: {}", e))?;

        if !resp.status().is_success() {
            break;
        }

        let page_json: Value = match resp.json() {
            Ok(v) => v,
            Err(_) => break,
        };

        let mut next_cont = None;
        extract_items_recursive(&page_json, &mut tracks, &mut next_cont);
        continuation = next_cont;
    }

    if tracks.is_empty() {
        return Err("Nenhuma música encontrada na playlist (ela pode estar vazia ou privada).".to_string());
    }

    for (idx, t) in tracks.iter_mut().enumerate() {
        t.index = idx + 1;
    }

    Ok(PlaylistResult {
        playlist_title,
        tracks,
    })
}

fn extract_playlist_title(data: &Value) -> Option<String> {
    data.get("metadata")?
        .get("playlistMetadataRenderer")?
        .get("title")?
        .as_str()
        .map(|s| s.to_string())
        .or_else(|| {
            data.get("header")?
                .get("pageHeaderRenderer")?
                .get("pageTitle")?
                .as_str()
                .map(|s| s.to_string())
        })
}

fn clean_channel_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(stripped) = trimmed.strip_suffix(" - Topic") {
        stripped.trim().to_string()
    } else if let Some(stripped) = trimmed.strip_suffix("VEVO") {
        stripped.trim().to_string()
    } else {
        trimmed.to_string()
    }
}

fn extract_items_recursive(
    val: &Value,
    tracks: &mut Vec<PlaylistTrack>,
    continuation: &mut Option<String>,
) {
    match val {
        Value::Object(map) => {
            // Novo formato YouTube (2025/2026): lockupViewModel
            if let Some(lockup) = map.get("lockupViewModel") {
                if let Some(meta) = lockup.get("metadata").and_then(|m| m.get("lockupMetadataViewModel")) {
                    let title = meta
                        .get("title")
                        .and_then(|t| t.get("content"))
                        .and_then(|c| c.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();

                    let artist = meta
                        .get("metadata")
                        .and_then(|m| m.get("contentMetadataViewModel"))
                        .and_then(|cm| cm.get("metadataRows"))
                        .and_then(|rows| rows.as_array())
                        .and_then(|arr| arr.first())
                        .and_then(|r| r.get("metadataParts"))
                        .and_then(|p| p.as_array())
                        .and_then(|arr| arr.first())
                        .and_then(|p| p.get("text"))
                        .and_then(|t| t.get("content"))
                        .and_then(|c| c.as_str())
                        .map(clean_channel_name)
                        .unwrap_or_default();

                    if !title.is_empty() && title != "[Private video]" && title != "[Deleted video]" {
                        tracks.push(PlaylistTrack {
                            index: 0,
                            title,
                            artist,
                        });
                    }
                }
                return;
            }

            // Formato clássico: playlistVideoRenderer
            if let Some(pv) = map.get("playlistVideoRenderer") {
                let title = pv
                    .get("title")
                    .and_then(|t| {
                        t.get("runs")
                            .and_then(|r| r.as_array())
                            .and_then(|a| a.first())
                            .and_then(|x| x.get("text"))
                            .and_then(|s| s.as_str())
                            .or_else(|| t.get("simpleText").and_then(|s| s.as_str()))
                    })
                    .unwrap_or("")
                    .trim()
                    .to_string();

                let artist = pv
                    .get("shortBylineText")
                    .and_then(|b| b.get("runs"))
                    .and_then(|r| r.as_array())
                    .and_then(|a| a.first())
                    .and_then(|x| x.get("text"))
                    .and_then(|s| s.as_str())
                    .map(clean_channel_name)
                    .unwrap_or_default();

                if !title.is_empty() && title != "[Private video]" && title != "[Deleted video]" {
                    tracks.push(PlaylistTrack {
                        index: 0,
                        title,
                        artist,
                    });
                }
                return;
            }

            // Token de continuação (novo formato)
            if let Some(civ) = map.get("continuationItemViewModel") {
                if continuation.is_none() {
                    if let Some(tok) = civ
                        .get("continuationCommand")
                        .and_then(|c| c.get("innertubeCommand"))
                        .and_then(|i| i.get("continuationCommand"))
                        .and_then(|c| c.get("token"))
                        .and_then(|t| t.as_str())
                    {
                        *continuation = Some(tok.to_string());
                    }
                }
                return;
            }

            // Token de continuação (formato clássico)
            if let Some(cir) = map.get("continuationItemRenderer") {
                if continuation.is_none() {
                    if let Some(tok) = cir
                        .get("continuationEndpoint")
                        .and_then(|e| e.get("continuationCommand"))
                        .and_then(|c| c.get("token"))
                        .and_then(|t| t.as_str())
                    {
                        *continuation = Some(tok.to_string());
                    }
                }
                return;
            }

            for v in map.values() {
                extract_items_recursive(v, tracks, continuation);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                extract_items_recursive(item, tracks, continuation);
            }
        }
        _ => {}
    }
}
