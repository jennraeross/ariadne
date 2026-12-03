//! Editor and export fonts: the system font database, egui font slots, and
//! attached font files.

use egui::FontId;

use crate::{ElStyle, EmbeddedFont, WritingApp};

/// Whether the installed-font catalog contributed to the cached family list.
static FONT_CATALOG_IN_FAMILIES: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

impl WritingApp {
    /// Lowercase match key for a CSS family name.
    pub(crate) fn font_key(name: &str) -> String {
        name.trim().to_lowercase()
    }

    /// Read the bytes behind a fontdb face (memory-mapped or on disk).
    pub(crate) fn face_bytes(db: &fontdb::Database, id: fontdb::ID) -> Option<(Vec<u8>, u32)> {
        let (source, index) = db.face_source(id)?;
        let data: Vec<u8> = match source {
            fontdb::Source::Binary(data) => AsRef::<[u8]>::as_ref(data.as_ref()).to_vec(),
            fontdb::Source::File(path) => std::fs::read(path).ok()?,
            fontdb::Source::SharedFile(_, data) => AsRef::<[u8]>::as_ref(data.as_ref()).to_vec(),
        };
        Some((data, index))
    }

    /// Editor body font: the picked system font, but only once egui has
    /// it bound — otherwise the built-in font. The guard matters because
    /// font insertion applies at the start of the next pass; using the
    /// custom family before that panics on the unbound family.
    pub(crate) fn editor_font(&self, ctx: &egui::Context, size: f32) -> FontId {
        let custom = egui::FontFamily::Name(Self::EDITOR_FONT_FAMILY.into());
        let bound = self.loaded_editor_font.is_some()
            && ctx.fonts(|f| f.definitions().families.contains_key(&custom));
        if bound {
            FontId::new(size, custom)
        } else {
            FontId::proportional(size)
        }
    }

    /// Sorted display names of installed system font families, for the
    /// Settings picker. Empty when system fonts are disabled (tests).
    /// Cached after first load so the Style tab doesn't re-sort every frame.
    pub(crate) fn system_font_families(&mut self) -> Vec<String> {
        if let Some(cached) = &self.cached_font_families {
            return cached.clone();
        }
        let Some(db) = self.system_font_db() else {
            return Vec::new();
        };
        let mut names: Vec<String> = db
            .faces()
            .filter_map(|f| f.families.first().map(|(n, _)| n.clone()))
            .collect();
        let catalog = craft_font_catalog::Catalog::global();
        let catalog_ready = catalog.is_ready();
        if catalog_ready {
            let known: std::collections::HashSet<String> =
                names.iter().map(|n| n.to_lowercase()).collect();
            for family in catalog.families().iter() {
                if !known.contains(&family.to_lowercase()) {
                    names.push(family.clone());
                }
            }
        }
        FONT_CATALOG_IN_FAMILIES.store(catalog_ready, std::sync::atomic::Ordering::Relaxed);
        names.sort();
        names.dedup();
        self.cached_font_families = Some(names.clone());
        names
    }

    /// Start a background system-font scan (once per run). The UI thread
    /// never blocks on `load_system_fonts`; the picker fills in when ready.
    /// Browser build: web pages cannot enumerate system fonts, so the scan
    /// never starts and the editor stays on its built-in families.
    pub(crate) fn kick_font_db_load(&mut self) {
        if cfg!(target_arch = "wasm32") {
            return;
        }
        if self.font_db.is_some() || self.font_db_rx.is_some() {
            return;
        }
        if std::env::var("ARIADNE_NO_SYSTEM_FONTS").is_ok() {
            return;
        }
        // The suite's catalog also sees fonts fontdb misses (font managers,
        // Adobe Fonts, Flatpak). It scans once, in the background.
        craft_font_catalog::Catalog::global().scan_in_background();
        let (tx, rx) = std::sync::mpsc::channel();
        self.font_db_rx = Some(rx);
        std::thread::spawn(move || {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();
            let _ = tx.send(db);
        });
    }

    /// Pick up a finished background font scan without blocking.
    pub(crate) fn poll_font_db(&mut self) -> bool {
        let mut done = false;
        if craft_font_catalog::Catalog::global().is_ready()
            && !FONT_CATALOG_IN_FAMILIES.load(std::sync::atomic::Ordering::Relaxed)
        {
            // The catalog finished after a list was cached: rebuild it.
            self.cached_font_families = None;
            done = true;
        }
        if self.font_db.is_none() {
            if let Some(rx) = &self.font_db_rx {
                if let Ok(db) = rx.try_recv() {
                    self.font_db = Some(db);
                    done = true;
                }
            }
        } else {
            done = false;
        }
        if done {
            self.cached_font_families = None;
            return true;
        }
        // Drop a dead receiver so we can retry synchronously later.
        if self.font_db.is_none() {
            if let Some(rx) = &self.font_db_rx {
                // `try_recv` on a disconnected channel errors; fall through
                // and let the sync path handle it below.
                let _ = rx;
            }
        }
        false
    }

    /// Merge one font into egui under the editor family. Binding applies
    /// at the start of the next pass; `editor_font` stays on built-in
    /// until then, so the unbound family is never used.
    pub(crate) fn insert_editor_font(ctx: &egui::Context, bytes: Vec<u8>, index: u32) {
        Self::merge_font_into_egui(ctx, Self::EDITOR_FONT_FAMILY, bytes, index);
    }

    /// Load the chosen editor font into egui (once per selection). The
    /// regular weight wins; anything missing or undecodable falls back to
    /// the built-in font until the choice changes. Binding applies next
    /// pass; `editor_font` guards on the actual binding, so a stale or
    /// fresh choice can never panic the layout.
    pub(crate) fn ensure_editor_font(&mut self, ctx: &egui::Context) {
        if self.loaded_editor_font == self.editor_font_family {
            return;
        }
        self.loaded_editor_font = None;
        let Some(wanted) = self.editor_font_family.clone() else {
            return;
        };
        let loaded = self
            .system_font_db()
            .and_then(|db| Self::query_regular_face(db, &wanted));
        let Some((bytes, index)) = loaded else {
            return;
        };
        Self::insert_editor_font(ctx, bytes, index);
        self.loaded_editor_font = Some(wanted);
    }

    /// Regular-weight system face for a family name, with its file bytes
    /// and face index. Shared by the editor and preview font loaders.
    pub(crate) fn query_regular_face(
        db: &fontdb::Database,
        family: &str,
    ) -> Option<(Vec<u8>, u32)> {
        // fontdb first: it is what the PDF path has always embedded, so the
        // output for a font both know stays byte-identical.
        let found = db
            .query(&fontdb::Query {
                families: &[fontdb::Family::Name(family)],
                weight: fontdb::Weight::NORMAL,
                stretch: fontdb::Stretch::Normal,
                style: fontdb::Style::Normal,
            })
            .and_then(|id| Self::face_bytes(db, id));
        found.or_else(|| Self::catalog_regular_face(family))
    }

    /// A family only the suite's catalog knows: a font manager's, Adobe Fonts,
    /// a Flatpak host's. None until the catalog has scanned, or when it has
    /// no such family.
    pub(crate) fn catalog_regular_face(family: &str) -> Option<(Vec<u8>, u32)> {
        let catalog = craft_font_catalog::Catalog::global();
        if !catalog.is_ready() {
            return None;
        }
        let (face, _) = catalog.resolve(family, "Regular")?;
        let data = catalog.load(&face).ok()?;
        Some((data.bytes.to_vec(), data.index))
    }

    /// Whether an egui family is bound right now (set_fonts and add_font
    /// both apply at the start of the next pass, so fresh inserts are
    /// unbound for the rest of the current one).
    pub(crate) fn preview_family_bound(ctx: &egui::Context, named: &egui::FontFamily) -> bool {
        ctx.fonts(|f| f.definitions().families.contains_key(named))
    }

    /// egui family for one rendered-preview run: the CSS family once its
    /// system font is bound, else the built-in proportional font. Never
    /// returns an unbound family, so preview layout cannot panic. Queued
    /// families converge to their font on the following pass.
    pub(crate) fn preview_font(&mut self, ctx: &egui::Context, el: &ElStyle) -> egui::FontFamily {
        let Some(family) = el.family.clone() else {
            return egui::FontFamily::Proportional;
        };
        let slot = format!("Preview {family}");
        let named = egui::FontFamily::Name(slot.clone().into());
        if Self::preview_family_bound(ctx, &named) {
            return named;
        }
        if self.preview_fonts_queued.insert(slot.clone()) {
            // First sighting: queue one load. It binds next pass; until
            // then the built-in fallback below keeps layout panic-free.
            let loaded = self
                .system_font_db()
                .and_then(|db| Self::query_regular_face(db, &family));
            if let Some((bytes, index)) = loaded {
                Self::merge_font_into_egui(ctx, &slot, bytes, index);
            }
        }
        egui::FontFamily::Proportional
    }

    /// Merge raw font bytes into egui under `slot`, bound to a family of
    /// the same name. Binding applies at the start of the next pass.
    pub(crate) fn merge_font_into_egui(
        ctx: &egui::Context,
        slot: &str,
        bytes: Vec<u8>,
        index: u32,
    ) {
        let mut data = egui::FontData::from_owned(bytes);
        data.index = index;
        let mut defs = ctx.fonts(|f| f.definitions().clone());
        defs.font_data
            .insert(slot.to_string(), std::sync::Arc::new(data));
        defs.families.insert(
            egui::FontFamily::Name(slot.to_owned().into()),
            vec![slot.to_string()],
        );
        ctx.set_fonts(defs);
    }

    /// Lazily built system font index. Disabled when the
    /// `ARIADNE_NO_SYSTEM_FONTS` env var is set, which the test suite uses
    /// to keep exports hermetic.
    pub(crate) fn system_font_db(&mut self) -> Option<&fontdb::Database> {
        if std::env::var("ARIADNE_NO_SYSTEM_FONTS").is_ok() {
            return None;
        }
        // Pick up a finished background scan first (non-blocking).
        if self.font_db.is_none() {
            if let Some(rx) = &self.font_db_rx {
                if let Ok(db) = rx.try_recv() {
                    self.font_db = Some(db);
                    self.cached_font_families = None;
                } else {
                    // Scan still running: don't block the UI thread.
                    // Fall back to a sync load only when no background
                    // scan was ever started (e.g. tests).
                    return self.font_db.as_ref();
                }
            }
        }
        if self.font_db.is_none() && self.font_db_rx.is_none() {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();
            self.font_db = Some(db);
        }
        self.font_db.as_ref()
    }

    /// Query installed fonts by CSS family name and weight.
    pub(crate) fn query_system_font(&mut self, family: &str, bold: bool) -> Option<EmbeddedFont> {
        let id = {
            let db = self.system_font_db()?;
            let fam = fontdb::Family::Name(family);
            db.query(&fontdb::Query {
                families: &[fam],
                weight: if bold {
                    fontdb::Weight::BOLD
                } else {
                    fontdb::Weight::NORMAL
                },
                stretch: fontdb::Stretch::Normal,
                style: fontdb::Style::Normal,
            })?
        };
        let db = self.system_font_db()?;
        let (bytes, index) = Self::face_bytes(db, id)?;
        let info = db.face(id)?;
        Some(EmbeddedFont {
            family: info
                .families
                .first()
                .map(|(n, _)| n.clone())
                .unwrap_or_else(|| family.to_string()),
            weight: info.weight,
            bytes,
            index,
        })
    }

    /// Generic installed font (sans or mono) for runs without a family.
    pub(crate) fn query_generic_font(&mut self, mono: bool, bold: bool) -> Option<EmbeddedFont> {
        let id = {
            let db = self.system_font_db()?;
            let fam = if mono {
                fontdb::Family::Monospace
            } else {
                fontdb::Family::SansSerif
            };
            db.query(&fontdb::Query {
                families: &[fam],
                weight: if bold {
                    fontdb::Weight::BOLD
                } else {
                    fontdb::Weight::NORMAL
                },
                stretch: fontdb::Stretch::Normal,
                style: fontdb::Style::Normal,
            })?
        };
        let db = self.system_font_db()?;
        let (bytes, index) = Self::face_bytes(db, id)?;
        let info = db.face(id)?;
        Some(EmbeddedFont {
            family: info
                .families
                .first()
                .map(|(n, _)| n.clone())
                .unwrap_or_default(),
            weight: info.weight,
            bytes,
            index,
        })
    }

    /// Read a user-attached font file and list every face it contains
    /// (collections hold several). Returns the display family of the first
    /// face, for the status message.
    pub(crate) fn probe_font_file(path: &str) -> Option<(String, Vec<EmbeddedFont>)> {
        let bytes = std::fs::read(path).ok()?;
        let mut probe = fontdb::Database::new();
        probe.load_font_data(bytes.clone());
        let mut faces: Vec<EmbeddedFont> = probe
            .faces()
            .map(|info| EmbeddedFont {
                family: info
                    .families
                    .first()
                    .map(|(n, _)| n.clone())
                    .unwrap_or_else(|| path.to_string()),
                weight: info.weight,
                bytes: bytes.clone(),
                index: info.index,
            })
            .collect();
        if faces.is_empty() {
            return None;
        }
        faces.sort_by_key(|f| f.index);
        let name = faces[0].family.clone();
        Some((name, faces))
    }

    /// Load all user-attached font files into a family-keyed map, preferring
    /// a weight-matching face. Unreadable files are reported, not fatal.
    pub(crate) fn attached_font_map(
        &self,
    ) -> (
        std::collections::HashMap<String, Vec<EmbeddedFont>>,
        Vec<String>,
    ) {
        let mut map: std::collections::HashMap<String, Vec<EmbeddedFont>> =
            std::collections::HashMap::new();
        let mut problems = Vec::new();
        for path in &self.attached_fonts {
            match Self::probe_font_file(path) {
                Some((_, faces)) => {
                    for face in faces {
                        map.entry(Self::font_key(&face.family))
                            .or_default()
                            .push(face);
                    }
                }
                None => problems.push(format!("Font file not found or unreadable: {path}")),
            }
        }
        (map, problems)
    }

    /// Pick the best attached face for a family: matching bold weight first.
    pub(crate) fn pick_attached<'a>(
        faces: &'a [EmbeddedFont],
        bold: bool,
    ) -> Option<&'a EmbeddedFont> {
        faces
            .iter()
            .find(|f| (f.weight == fontdb::Weight::BOLD) == bold)
            .or_else(|| faces.first())
    }
}
