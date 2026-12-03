//! Attached images: resolving a reference to bytes, caching dimensions,
//! attaching, clipboard paste, and inserting at the caret.

use std::path::PathBuf;

use crate::{gdrive, AttachedImage, SystemTime, WritingApp, UNIX_EPOCH};

impl WritingApp {
    /// Image kind from magic bytes. Only web-friendly formats are accepted.
    /// What to store for an attached picture. PNG, JPEG and GIF are kept
    /// byte for byte; anything else (WebP, TIFF, BMP, HEIC from a phone…)
    /// is decoded by craft-image-codecs and re-encoded as PNG, so the editor
    /// preview and the exporters, which embed only the three web formats,
    /// all understand it.
    pub(crate) fn prepare_image(bytes: &[u8]) -> Option<(Vec<u8>, &'static str)> {
        if let Some(kind) = Self::sniff_image_kind(bytes) {
            return Some((bytes.to_vec(), kind));
        }
        let img = craft_image_codecs::decode(bytes).ok()?;
        if img.width() == 0 || img.height() == 0 {
            return None;
        }
        let png = craft_image_codecs::encode(
            &img,
            craft_image_codecs::Format::Png,
            &craft_image_codecs::EncodeOptions::default(),
        )
        .ok()?;
        Some((png, "png"))
    }

    pub(crate) fn sniff_image_kind(bytes: &[u8]) -> Option<&'static str> {
        if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
            Some("png")
        } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some("jpg")
        } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            Some("gif")
        } else {
            None
        }
    }

    /// Folder next to the save file that holds attached image files.
    pub(crate) fn assets_dir() -> Option<PathBuf> {
        Self::library_path()?
            .parent()
            .map(|p| p.join("ariadne-assets"))
    }

    /// Resolve an image `src` to bytes plus a lowercase extension.
    /// Supports `attachment:<id>`, `data:` URIs, and file paths (absolute,
    /// `file://`, or relative to the assets folder). Remote URLs are never
    /// fetched, so exports stay deterministic and offline-safe.
    /// Results are cached per `src` so presenter open/export don't re-read
    /// files for every slide.
    pub(crate) fn resolve_image_bytes(&self, src: &str) -> Option<(Vec<u8>, String)> {
        let key = src.trim().to_string();
        if let Some(cached) = self.image_bytes_cache.borrow().get(&key) {
            return cached.clone();
        }
        let out = Self::resolve_image_bytes_uncached(
            &self.attached_images,
            self.icloud_dir.as_deref(),
            &key,
        );
        self.image_bytes_cache.borrow_mut().insert(key, out.clone());
        // Attachment registry changes invalidate the cache lazily: callers
        // that mutate `attached_images` should clear it (see below).
        out
    }

    /// Uncached image resolution, shared by the UI and the export worker.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    pub(crate) fn resolve_image_bytes_uncached(
        attached_images: &[AttachedImage],
        icloud_dir: Option<&str>,
        src: &str,
    ) -> Option<(Vec<u8>, String)> {
        let src = src.trim();
        if let Some(id) = src.strip_prefix("attachment:") {
            // Browser build: the in-memory image store replaces the assets
            // folder (and the sync mirrors, which don't exist on web).
            #[cfg(target_arch = "wasm32")]
            {
                if let Some((bytes, ext)) = crate::web::images_get(id) {
                    if Self::sniff_image_kind(&bytes).is_some() {
                        let kind = if ext == "jpg" { "jpg".to_string() } else { ext };
                        return Some((bytes, kind));
                    }
                }
                return None;
            }
            let meta = attached_images.iter().find(|a| a.id == id)?;
            // Local assets first, then the synced mirrors (covers images
            // attached on another device via iCloud or Google Drive).
            let mut candidates = Vec::new();
            if let Some(dir) = Self::assets_dir() {
                candidates.push(dir.join(format!("{}.{}", meta.id, meta.ext)));
            }
            if let Some(store) = Self::icloud_store_dir(icloud_dir) {
                candidates.push(
                    store
                        .join("attachments")
                        .join(format!("{}.{}", meta.id, meta.ext)),
                );
            }
            if let Some(stage) = gdrive::staging_dir() {
                candidates.push(
                    stage
                        .join("attachments")
                        .join(format!("{}.{}", meta.id, meta.ext)),
                );
            }
            for path in candidates {
                if let Ok(bytes) = std::fs::read(&path) {
                    if let Some(kind) = Self::sniff_image_kind(&bytes) {
                        return Some((bytes, kind.to_string()));
                    }
                }
            }
            return None;
        }
        if let Some(rest) = src.strip_prefix("data:") {
            let (_, data) = rest.split_once(";base64,")?;
            // Whitespace inside data URIs is ignored per spec.
            let compact: String = data.chars().filter(|c| !c.is_whitespace()).collect();
            use base64::Engine as _;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(compact)
                .ok()?;
            let kind = Self::sniff_image_kind(&bytes)?;
            return Some((bytes, kind.to_string()));
        }
        if src.starts_with("http://") || src.starts_with("https://") {
            return None;
        }
        let path = src
            .strip_prefix("file://")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(src));
        let path = if path.is_absolute() {
            path
        } else if let Some(assets) = Self::assets_dir() {
            // Relative paths resolve against the assets folder first, then
            // next to the library file itself.
            let cand = assets.join(&path);
            if cand.is_file() {
                cand
            } else {
                Self::library_path()
                    .and_then(|p| p.parent().map(|d| d.join(&path)))
                    .unwrap_or(cand)
            }
        } else {
            path
        };
        let bytes = std::fs::read(path).ok()?;
        let kind = Self::sniff_image_kind(&bytes)?;
        Some((bytes, kind.to_string()))
    }

    /// Pixel dimensions of an image, or None if it cannot be decoded.
    pub(crate) fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
        image::load_from_memory(bytes)
            .ok()
            .map(|img| (img.width(), img.height()))
    }

    /// Cached dimensions keyed by `src` so exports don't decode the same
    /// file twice (once for layout, once for embedding).
    pub(crate) fn image_dimensions_cached(&self, src: &str, bytes: &[u8]) -> Option<(u32, u32)> {
        if let Some(cached) = self.image_dims_cache.borrow().get(src) {
            return *cached;
        }
        let out = Self::image_dimensions(bytes);
        self.image_dims_cache
            .borrow_mut()
            .insert(src.to_string(), out);
        out
    }

    /// Clear image caches when the attachment registry changes.
    pub(crate) fn clear_image_caches(&self) {
        self.image_bytes_cache.borrow_mut().clear();
        self.image_dims_cache.borrow_mut().clear();
    }

    /// Attach an image file to the library: copy it into the assets folder
    /// (deduped by content) and return the new attachment id.
    /// Browser build: bytes live in the in-memory image store (persisted to
    /// `localStorage`) instead of the assets folder.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    pub(crate) fn attach_image_bytes(
        &mut self,
        bytes: &[u8],
        name: &str,
        ext: &str,
    ) -> Option<String> {
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(id) = crate::web::images_find_by_bytes(bytes) {
                return Some(id);
            }
            let id = format!(
                "img-{}-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0),
                self.attached_images.len()
            );
            crate::web::images_insert(
                id.clone(),
                name.to_string(),
                ext.to_string(),
                bytes.to_vec(),
            );
            self.attached_images.push(AttachedImage {
                id: id.clone(),
                name: name.to_string(),
                ext: ext.to_string(),
            });
            self.clear_image_caches();
            self.save_library();
            return Some(id);
        }
        // Reuse an existing attachment with identical content.
        if let Some(dir) = Self::assets_dir() {
            for att in &self.attached_images {
                let path = dir.join(format!("{}.{}", att.id, att.ext));
                if let Ok(existing) = std::fs::read(&path) {
                    if existing == bytes {
                        return Some(att.id.clone());
                    }
                }
            }
            std::fs::create_dir_all(&dir).ok()?;
            let id = format!(
                "img-{}-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0),
                self.attached_images.len()
            );
            std::fs::write(dir.join(format!("{id}.{ext}")), bytes).ok()?;
            self.attached_images.push(AttachedImage {
                id: id.clone(),
                name: name.to_string(),
                ext: ext.to_string(),
            });
            self.clear_image_caches();
            self.save_library();
            return Some(id);
        }
        None
    }

    /// Validate, store, and reference one image's bytes. Returns true when
    /// attached: the bytes decode as PNG/JPEG/GIF, are copied into the
    /// assets folder (deduped by content), and a
    /// `![name](attachment:id)` reference is inserted at the editor cursor
    /// (or appended when it has no focus). Failures set `status`.
    pub(crate) fn attach_one_image(
        &mut self,
        ctx: &egui::Context,
        bytes: &[u8],
        name: &str,
    ) -> bool {
        let name = if name.is_empty() { "image" } else { name };
        let Some((bytes, kind)) = Self::prepare_image(bytes) else {
            self.status = format!("Could not read {name} as an image");
            return false;
        };
        // Decode once here so corrupt files are rejected up front and the
        // exporters can rely on the bytes being valid.
        if Self::image_dimensions(&bytes).is_none() {
            self.status = format!("Could not decode {name}");
            return false;
        }
        let ext = if kind == "jpg" { "jpg" } else { kind };
        let Some(id) = self.attach_image_bytes(&bytes, name, ext) else {
            self.status = "Could not store the attachment".to_string();
            return false;
        };
        self.insert_at_cursor(ctx, &format!("![{name}](attachment:{id})\n"));
        true
    }

    /// Encode raw RGBA pixels as PNG bytes for `attach_one_image`. None
    /// when the dimensions and buffer disagree or encoding fails.
    pub(crate) fn encode_png_rgba(width: usize, height: usize, rgba: Vec<u8>) -> Option<Vec<u8>> {
        let pixels =
            image::RgbaImage::from_raw(width.try_into().ok()?, height.try_into().ok()?, rgba)?;
        let mut buf = Vec::new();
        image::DynamicImage::ImageRgba8(pixels)
            .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
            .ok()?;
        Some(buf)
    }

    /// Read an RGBA image off the system clipboard and PNG-encode it for
    /// `attach_one_image`. None when the clipboard holds no image (or its
    /// pixels cannot be encoded), so text paste proceeds untouched.
    /// Browser build: no OS clipboard image API is wired up yet, so image
    /// paste reads nothing (drag-and-drop still works) and text is untouched.
    pub(crate) fn clipboard_image_png() -> Option<Vec<u8>> {
        #[cfg(target_arch = "wasm32")]
        {
            return None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut clipboard = arboard::Clipboard::new().ok()?;
            let img = clipboard.get_image().ok()?;
            Self::encode_png_rgba(img.width, img.height, img.bytes.into_owned())
        }
    }

    /// Paste a clipboard image into the focused sheet when one is there.
    /// Returns true when an image was attached (the keypress should be
    /// consumed); false leaves normal text paste alone.
    pub(crate) fn paste_clipboard_image(&mut self, ctx: &egui::Context) -> bool {
        if self.sheets.is_empty() {
            return false;
        }
        let Some(png) = Self::clipboard_image_png() else {
            return false;
        };
        if self.attach_one_image(ctx, &png, "pasted image") {
            self.status = "Attached 1 image".to_string();
            self.save_library();
            true
        } else {
            false
        }
    }

    /// Insert text at the focused sheet editor's cursor, or append to the
    /// focused sheet when the editor is not focused.
    pub(crate) fn insert_at_cursor(&mut self, ctx: &egui::Context, text: &str) {
        let targets = self.editor_targets();
        let mut sel = self.selected_sheet;
        // Prefer whichever selected sheet's editor actually has focus.
        for idx in &targets {
            let edit_id = self.editor_widget_id(*idx);
            if ctx.memory(|m| m.has_focus(edit_id)) {
                sel = *idx;
                break;
            }
        }
        let edit_id = self.editor_widget_id(sel);
        let Some(sheet) = self.sheets.get_mut(sel) else {
            return;
        };
        if let Some(mut state) = egui::TextEdit::load_state(ctx, edit_id) {
            if let Some(range) = state.cursor.char_range() {
                let at: usize = range.primary.index.0.min(sheet.content.chars().count());
                let byte: usize = sheet.content.chars().take(at).map(|c| c.len_utf8()).sum();
                sheet.content.insert_str(byte, text);
                let mut c = range.primary;
                c.index = (at + text.chars().count()).into();
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::one(c)));
                egui::TextEdit::store_state(ctx, edit_id, state);
                sheet.modified = SystemTime::now();
                self.save_library();
                return;
            }
        }
        // No cursor to place: append instead.
        if !sheet.content.ends_with('\n') {
            sheet.content.push('\n');
        }
        sheet.content.push_str(text);
        sheet.modified = SystemTime::now();
        self.save_library();
    }
}

impl WritingApp {
    /// Parse a whole-line image reference `![alt](src)`. Returns `None` for
    /// anything else (inline images stay plain text for now).
    pub(crate) fn parse_image_ref(line: &str) -> Option<(String, String)> {
        let line = line.trim();
        let rest = line.strip_prefix("![")?;
        let close = rest.find(']')?;
        if !rest[close..].starts_with("](") || !rest.ends_with(')') {
            return None;
        }
        let alt = rest[..close].to_string();
        let src = rest[close + 2..rest.len() - 1].trim().to_string();
        if src.is_empty() {
            None
        } else {
            Some((alt, src))
        }
    }

    /// True for lines that are just an image reference.
    pub(crate) fn is_image_line(line: &str) -> bool {
        Self::parse_image_ref(line).is_some()
    }
}
