use std::fs;
use std::path::{Path, PathBuf};

use id3::frame::{Picture, PictureType};
use id3::{Tag, TagLike, Version};

use crate::downloader::crop_cover_to_square;
use crate::matcher::{clean_display_title, sanitize_filename};

#[derive(Debug, Clone)]
pub struct LibraryEntry {
    pub path: PathBuf,
    pub file_name: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub track: Option<u32>,
    pub cover_dims: Option<(u32, u32)>,
    pub cover_is_square: bool,
    pub suggested_clean_name: Option<String>,
}

/// Carrega metadados e dimensões da capa de todos os arquivos MP3 de uma pasta.
pub fn inspect_library(folder: &Path) -> Result<Vec<LibraryEntry>, String> {
    let entries = fs::read_dir(folder)
        .map_err(|e| format!("Não foi possível abrir '{}': {}", folder.display(), e))?;

    let mut out = Vec::new();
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

        let (title, artist, album, track, cover_dims, cover_is_square) =
            match Tag::read_from_path(&path) {
                Ok(tag) => {
                    let title = tag.title().unwrap_or("").to_string();
                    let artist = tag.artist().unwrap_or("").to_string();
                    let album = tag.album().unwrap_or("").to_string();
                    let track = tag.track();
                    let mut dims = None;
                    let mut is_sq = false;
                    if let Some(pic) = tag.pictures().next() {
                        if let Ok(img) = image::load_from_memory(&pic.data) {
                            let (w, h) = (img.width(), img.height());
                            dims = Some((w, h));
                            if w > 0 && h > 0 {
                                let r = w as f32 / h as f32;
                                is_sq = (0.92..=1.10).contains(&r);
                            }
                        }
                    }
                    (title, artist, album, track, dims, is_sq)
                }
                Err(_) => (String::new(), String::new(), String::new(), None, None, false),
            };

        let cleaned = format!("{}.mp3", sanitize_filename(&clean_display_title(&stem)));
        let suggested_clean_name = if cleaned != file_name && !cleaned.is_empty() {
            Some(cleaned)
        } else {
            None
        };

        out.push(LibraryEntry {
            path,
            file_name,
            title,
            artist,
            album,
            track,
            cover_dims,
            cover_is_square,
            suggested_clean_name,
        });
    }

    out.sort_by(|a, b| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()));
    Ok(out)
}

/// Recorta em 1:1 todas as capas não quadradas dos caminhos informados e salva em ID3v2.3.
pub fn batch_square_crop_covers(paths: &[PathBuf]) -> (usize, usize) {
    let mut updated = 0;
    let mut errors = 0;

    for path in paths {
        let Ok(mut tag) = Tag::read_from_path(path) else {
            errors += 1;
            continue;
        };
        let Some(pic) = tag.pictures().next().cloned() else {
            continue;
        };
        match crop_cover_to_square(&pic.data) {
            Ok(cropped) => {
                tag.remove_all_pictures();
                tag.add_frame(Picture {
                    mime_type: "image/jpeg".to_string(),
                    picture_type: PictureType::CoverFront,
                    description: "Cover".to_string(),
                    data: cropped,
                });
                if tag.write_to_path(path, Version::Id3v23).is_ok() {
                    updated += 1;
                } else {
                    errors += 1;
                }
            }
            Err(_) => errors += 1,
        }
    }

    (updated, errors)
}

/// Renomeia arquivos removendo ruído do YouTube sem sobrescrever existentes.
pub fn batch_clean_filenames(renames: &[(PathBuf, String)]) -> (usize, usize) {
    let mut renamed = 0;
    let mut skipped_or_err = 0;

    for (path, new_name) in renames {
        let Some(parent) = path.parent() else {
            skipped_or_err += 1;
            continue;
        };
        let dest = parent.join(new_name);
        if dest.exists() || &dest == path {
            skipped_or_err += 1;
            continue;
        }
        if fs::rename(path, &dest).is_ok() {
            renamed += 1;
        } else {
            skipped_or_err += 1;
        }
    }

    (renamed, skipped_or_err)
}

/// Salva edição rápida de tags (e opcionalmente nova capa recortada 1:1) em ID3v2.3.
pub fn save_single_tag(
    path: &Path,
    title: &str,
    artist: &str,
    album: &str,
    track: Option<u32>,
    new_cover_path: Option<&Path>,
) -> Result<(), String> {
    let mut tag = Tag::read_from_path(path).unwrap_or_else(|_| Tag::with_version(Version::Id3v23));
    tag.set_title(title.trim());
    tag.set_artist(artist.trim());
    tag.set_album(album.trim());
    match track {
        Some(n) if n > 0 => tag.set_track(n),
        _ => tag.remove_track(),
    }

    if let Some(cover_p) = new_cover_path {
        let bytes = fs::read(cover_p).map_err(|e| format!("Erro ao ler imagem: {}", e))?;
        let cropped = crop_cover_to_square(&bytes).unwrap_or(bytes);
        tag.remove_all_pictures();
        tag.add_frame(Picture {
            mime_type: "image/jpeg".to_string(),
            picture_type: PictureType::CoverFront,
            description: "Cover".to_string(),
            data: cropped,
        });
    }

    tag.write_to_path(path, Version::Id3v23)
        .map_err(|e| format!("Erro ao salvar tags: {}", e))
}
