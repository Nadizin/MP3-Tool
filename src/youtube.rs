use regex::Regex;
use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::sync::OnceLock;
use std::time::Duration;

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct PlaylistTrack {
    pub index: usize,
    pub video_id: String,
    pub url: String,
    pub title: String,
    pub artist: String,
    pub duration_secs: Option<u64>,
    pub thumbnail_url: Option<String>,
}

impl PlaylistTrack {
    pub fn duration_label(&self) -> String {
        match self.duration_secs {
            Some(secs) => {
                let h = secs / 3600;
                let m = (secs % 3600) / 60;
                let s = secs % 60;
                if h > 0 {
                    format!("{}:{:02}:{:02}", h, m, s)
                } else {
                    format!("{}:{:02}", m, s)
                }
            }
            None => "--:--".to_string(),
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct PlaylistResult {
    pub playlist_title: String,
    pub is_single_video: bool,
    pub tracks: Vec<PlaylistTrack>,
}

fn re_list_id() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[?&]list=([A-Za-z0-9_-]+)").unwrap())
}

fn re_video_id_param() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[?&]v=([A-Za-z0-9_-]{11})").unwrap())
}

fn re_short_video_id() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:youtu\.be/|youtube\.com/(?:shorts|embed|live)/)([A-Za-z0-9_-]{11})")
            .unwrap()
    })
}

fn re_bare_video_id() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9_-]{11}$").unwrap())
}

fn re_innertube_key() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#""INNERTUBE_API_KEY":"([^"]+)""#).unwrap())
}

/// Extrai o ID da playlist a partir de uma URL do YouTube, YouTube Music ou ID direto.
pub fn extract_playlist_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(cap) = re_list_id().captures(trimmed) {
        return cap.get(1).map(|m| m.as_str().to_string());
    }

    // Se for um ID direto (não tem URL/espaços e não é um ID puro de 11 chars de vídeo)
    if !trimmed.contains('/')
        && !trimmed.contains('?')
        && !trimmed.contains(' ')
        && !re_bare_video_id().is_match(trimmed)
        && trimmed.len() >= 12
    {
        return Some(trimmed.to_string());
    }

    None
}

/// Extrai o ID de vídeo de uma URL do YouTube/YT Music/youtu.be ou ID de 11 chars.
pub fn extract_video_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    if re_bare_video_id().is_match(trimmed) {
        return Some(trimmed.to_string());
    }

    if let Some(cap) = re_video_id_param().captures(trimmed) {
        return cap.get(1).map(|m| m.as_str().to_string());
    }

    re_short_video_id()
        .captures(trimmed)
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

/// Busca uma playlist OU vídeo único usando o motor nativo com fallback automático para `yt-dlp`.
pub fn fetch_single_or_playlist_smart(
    url_or_id: &str,
    force_ytdlp: bool,
) -> Result<(PlaylistResult, FetchEngine), String> {
    let trimmed = url_or_id.trim();
    if trimmed.is_empty() {
        return Err("Cole um link ou ID do YouTube / YouTube Music.".to_string());
    }

    // Prioriza playlist se houver parâmetro ?list= (exceto se o link for só vídeo)
    if let Some(list_id) = extract_playlist_id(trimmed) {
        let normalized_url = format!("https://www.youtube.com/playlist?list={}", list_id);
        if force_ytdlp {
            let res = crate::ytdlp::fetch_via_ytdlp(&normalized_url)?;
            return Ok((res, FetchEngine::YtDlpDirect));
        }
        return match fetch_playlist(&list_id) {
            Ok(res) => Ok((res, FetchEngine::Native)),
            Err(native_err) => match crate::ytdlp::fetch_via_ytdlp(&normalized_url) {
                Ok(res) => Ok((res, FetchEngine::YtDlpFallback)),
                Err(ytdlp_err) => Err(format!(
                    "Motor nativo falhou ({}) e o fallback yt-dlp também falhou ({}).",
                    native_err, ytdlp_err
                )),
            },
        };
    }

    // Vídeo único
    if let Some(vid) = extract_video_id(trimmed) {
        let normalized_url = format!("https://www.youtube.com/watch?v={}", vid);
        if force_ytdlp {
            let res = crate::ytdlp::fetch_via_ytdlp(&normalized_url)?;
            return Ok((res, FetchEngine::YtDlpDirect));
        }
        return match fetch_single_video_native(&vid) {
            Ok(res) => Ok((res, FetchEngine::Native)),
            Err(native_err) => match crate::ytdlp::fetch_via_ytdlp(&normalized_url) {
                Ok(res) => Ok((res, FetchEngine::YtDlpFallback)),
                Err(ytdlp_err) => Err(format!(
                    "Falha ao buscar vídeo. Nativo: {} | yt-dlp: {}",
                    native_err, ytdlp_err
                )),
            },
        };
    }

    // Caso seja outra URL suportada pelo yt-dlp (ex: SoundCloud, Bandcamp, album URL)
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let res = crate::ytdlp::fetch_via_ytdlp(trimmed)?;
        return Ok((res, FetchEngine::YtDlpDirect));
    }

    Err("Link ou ID inválido. Use uma URL de playlist (?list=...) ou vídeo (watch?v=... / youtu.be/...)."
        .to_string())
}

/// Busca rápida de JSON `ytInitialData` sem backtracking de regex (O(n) linear).
fn extract_yt_initial_data(html: &str) -> Option<&str> {
    const MARKERS: &[&str] = &[
        "var ytInitialData = ",
        "window[\"ytInitialData\"] = ",
        "ytInitialData = ",
    ];
    for marker in MARKERS {
        if let Some(pos) = html.find(marker) {
            let start = pos + marker.len();
            let rest = &html[start..];
            if !rest.starts_with('{') {
                continue;
            }
            if let Some(end) = rest.find(";</script>") {
                return Some(&rest[..end]);
            }
            if let Some(end) = rest.find(";\n") {
                return Some(&rest[..end]);
            }
        }
    }
    None
}

fn fetch_single_video_native(video_id: &str) -> Result<PlaylistResult, String> {
    let url = format!("https://www.youtube.com/oembed?url=https://www.youtube.com/watch?v={}&format=json", video_id);
    let client = Client::builder()
        .user_agent("MP3Tool/2.0")
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|e| format!("Erro ao criar cliente HTTP: {}", e))?;

    let resp = client
        .get(&url)
        .send()
        .map_err(|e| format!("Erro ao consultar vídeo: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("YouTube retornou HTTP {}", resp.status()));
    }
    let json: Value = resp
        .json()
        .map_err(|e| format!("Erro ao ler resposta do vídeo: {}", e))?;

    let title = json
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if title.is_empty() {
        return Err("Não foi possível obter o título do vídeo.".to_string());
    }
    let artist = json
        .get("author_name")
        .and_then(|v| v.as_str())
        .map(clean_channel_name)
        .unwrap_or_default();
    let thumb = json
        .get("thumbnail_url")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or_else(|| Some(format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", video_id)));

    Ok(PlaylistResult {
        playlist_title: title.clone(),
        is_single_video: true,
        tracks: vec![PlaylistTrack {
            index: 1,
            video_id: video_id.to_string(),
            url: format!("https://www.youtube.com/watch?v={}", video_id),
            title,
            artist,
            duration_secs: None,
            thumbnail_url: thumb,
        }],
    })
}

/// Busca todas as faixas de uma playlist pública/não-listada do YouTube ou YouTube Music.
pub fn fetch_playlist(url_or_id: &str) -> Result<PlaylistResult, String> {
    let list_id = extract_playlist_id(url_or_id)
        .ok_or_else(|| "URL ou ID de playlist inválido. Use um link com ?list=...".to_string())?;

    let url = format!("https://www.youtube.com/playlist?list={}", list_id);

    let client = Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36")
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|e| format!("Erro ao criar cliente HTTP: {}", e))?;

    let html = client
        .get(&url)
        .header("Accept-Language", "en-US,en;q=0.9,pt-BR;q=0.8")
        .send()
        .map_err(|e| format!("Erro ao acessar YouTube: {}", e))?
        .text()
        .map_err(|e| format!("Erro ao ler resposta do YouTube: {}", e))?;

    let json_str = extract_yt_initial_data(&html).ok_or_else(|| {
        "Não foi possível extrair dados da playlist. Verifique se ela é pública ou não-listada."
            .to_string()
    })?;

    let initial_data: Value = serde_json::from_str(json_str)
        .map_err(|e| format!("Erro ao interpretar JSON do YouTube: {}", e))?;

    let playlist_title = extract_playlist_title(&initial_data).unwrap_or_else(|| list_id.clone());

    let api_key = re_innertube_key()
        .captures(&html)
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
            break;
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

        let resp = match client.post(&browse_url).json(&body).send() {
            Ok(r) => r,
            Err(_) => break,
        };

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
        return Err(
            "Nenhuma música encontrada na playlist (ela pode estar vazia ou privada).".to_string(),
        );
    }

    for (idx, t) in tracks.iter_mut().enumerate() {
        t.index = idx + 1;
    }

    Ok(PlaylistResult {
        playlist_title,
        is_single_video: false,
        tracks,
    })
}

fn extract_playlist_title(data: &Value) -> Option<String> {
    data.get("metadata")
        .and_then(|m| m.get("playlistMetadataRenderer"))
        .and_then(|p| p.get("title"))
        .and_then(|t| t.as_str())
        .map(|s| s.to_string())
        .or_else(|| {
            data.get("header")
                .and_then(|h| h.get("pageHeaderRenderer"))
                .and_then(|p| p.get("pageTitle"))
                .and_then(|t| t.as_str())
                .map(|s| s.to_string())
        })
}

pub fn clean_channel_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(stripped) = trimmed.strip_suffix(" - Topic") {
        stripped.trim().to_string()
    } else if let Some(stripped) = trimmed.strip_suffix("VEVO") {
        stripped.trim().to_string()
    } else {
        trimmed.to_string()
    }
}

fn parse_duration_text(s: &str) -> Option<u64> {
    let parts: Vec<&str> = s.trim().split(':').collect();
    match parts.len() {
        2 => {
            let m = parts[0].parse::<u64>().ok()?;
            let sec = parts[1].parse::<u64>().ok()?;
            Some(m * 60 + sec)
        }
        3 => {
            let h = parts[0].parse::<u64>().ok()?;
            let m = parts[1].parse::<u64>().ok()?;
            let sec = parts[2].parse::<u64>().ok()?;
            Some(h * 3600 + m * 60 + sec)
        }
        _ => None,
    }
}

fn pick_best_thumbnail(val: &Value) -> Option<String> {
    let arr = val.get("thumbnails")?.as_array()?;
    arr.iter()
        .filter_map(|item| {
            let url = item.get("url")?.as_str()?;
            let w = item.get("width").and_then(|x| x.as_u64()).unwrap_or(0);
            Some((w, url))
        })
        .max_by_key(|(w, _)| *w)
        .map(|(_, url)| {
            if url.starts_with("//") {
                format!("https:{}", url)
            } else {
                url.to_string()
            }
        })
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
                let video_id = lockup
                    .get("contentId")
                    .and_then(|c| c.as_str())
                    .unwrap_or("")
                    .to_string();
                let thumb = lockup
                    .get("contentImage")
                    .and_then(|ci| ci.get("thumbnailViewModel"))
                    .and_then(|tm| tm.get("image"))
                    .and_then(|img| img.get("sources"))
                    .and_then(|sources| sources.as_array())
                    .and_then(|arr| arr.last())
                    .and_then(|s| s.get("url"))
                    .and_then(|u| u.as_str())
                    .map(|s| {
                        if s.starts_with("//") {
                            format!("https:{}", s)
                        } else {
                            s.to_string()
                        }
                    })
                    .or_else(|| {
                        if !video_id.is_empty() {
                            Some(format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", video_id))
                        } else {
                            None
                        }
                    });

                if let Some(meta) = lockup
                    .get("metadata")
                    .and_then(|m| m.get("lockupMetadataViewModel"))
                {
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

                    if !title.is_empty()
                        && title != "[Private video]"
                        && title != "[Deleted video]"
                    {
                        let url = if !video_id.is_empty() {
                            format!("https://www.youtube.com/watch?v={}", video_id)
                        } else {
                            String::new()
                        };
                        tracks.push(PlaylistTrack {
                            index: 0,
                            video_id,
                            url,
                            title,
                            artist,
                            duration_secs: None,
                            thumbnail_url: thumb,
                        });
                    }
                }
                return;
            }

            // Formato clássico: playlistVideoRenderer
            if let Some(pv) = map.get("playlistVideoRenderer") {
                let video_id = pv
                    .get("videoId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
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

                let duration_secs = pv
                    .get("lengthSeconds")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.parse::<u64>().ok())
                    .or_else(|| {
                        pv.get("lengthText")
                            .and_then(|t| t.get("simpleText"))
                            .and_then(|s| s.as_str())
                            .and_then(parse_duration_text)
                    });

                let thumbnail_url = pv
                    .get("thumbnail")
                    .and_then(pick_best_thumbnail)
                    .or_else(|| {
                        if !video_id.is_empty() {
                            Some(format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", video_id))
                        } else {
                            None
                        }
                    });

                if !title.is_empty() && title != "[Private video]" && title != "[Deleted video]" {
                    let url = if !video_id.is_empty() {
                        format!("https://www.youtube.com/watch?v={}", video_id)
                    } else {
                        String::new()
                    };
                    tracks.push(PlaylistTrack {
                        index: 0,
                        video_id,
                        url,
                        title,
                        artist,
                        duration_secs,
                        thumbnail_url,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_ids() {
        assert_eq!(
            extract_playlist_id("https://www.youtube.com/playlist?list=PLabc123_XYZ"),
            Some("PLabc123_XYZ".into())
        );
        assert_eq!(
            extract_video_id("https://youtu.be/dQw4w9WgXcQ"),
            Some("dQw4w9WgXcQ".into())
        );
        assert_eq!(
            extract_video_id("https://music.youtube.com/watch?v=dQw4w9WgXcQ&list=RD123"),
            Some("dQw4w9WgXcQ".into())
        );
        assert_eq!(extract_playlist_id("dQw4w9WgXcQ"), None);
    }

    #[test]
    fn test_linear_initial_data_extraction() {
        let html = r#"<html><script>var ytInitialData = {"a":1,"b":"ok"};</script></html>"#;
        assert_eq!(extract_yt_initial_data(html), Some(r#"{"a":1,"b":"ok"}"#));
    }
}
