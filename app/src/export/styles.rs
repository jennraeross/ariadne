//! Export CSS: the built-in style templates, the style files on disk, and
//! applying one to the app.

use std::path::PathBuf;

use crate::WritingApp;

#[cfg(feature = "dialogs")]
use crate::PendingDialog;

/// Starter content for the "New style" editor.
pub(crate) const STYLE_TEMPLATE: &str = "/* My style — describe it here. */\nbody {\n  color: #222233;\n  font-size: 14px;\n  line-height: 1.6;\n}\nh1 {\n  color: #b00020;\n}\na {\n  color: #0066cc;\n}\n@page {\n  size: A4;\n  margin: 2cm;\n}\n";

/// A prebuilt professional theme: neutral sans-serif type, restrained
/// color, print-ready page setup. Only uses properties the fixed formats
/// understand, so it looks the same everywhere.
pub(crate) const PROFESSIONAL_STYLE: &str = "/* Professional — a clean, neutral theme for exports. */\n/* Only color, font size/weight/style, alignment, line height, */\n/* indents, page breaks, @page size and margins map onto PDF, Word */\n/* and RTF; everything else applies to HTML and ePub. */\nbody {\n  font-family: \"Helvetica Neue\", Helvetica, Arial, sans-serif;\n  color: #1f2933;\n  font-size: 11pt;\n  line-height: 1.65;\n  margin-bottom: 6pt;\n}\nh1 {\n  font-size: 24pt;\n  font-weight: bold;\n  color: #0f2a44;\n  margin-bottom: 12pt;\n}\nh2 {\n  font-size: 16pt;\n  font-weight: bold;\n  color: #1b3a5c;\n  margin-bottom: 8pt;\n}\nh3 {\n  font-size: 12.5pt;\n  font-weight: bold;\n  color: #1b3a5c;\n}\na {\n  color: #0066cc;\n}\nblockquote {\n  color: #52616f;\n  font-style: italic;\n  margin-left: 18pt;\n}\npre {\n  font-family: \"SF Mono\", Menlo, Consolas, monospace;\n  font-size: 9.5pt;\n}\n@page {\n  size: A4;\n  margin: 2.5cm 2cm;\n}\n";

/// Manuscript — standard submission format: 11pt Courier, double-spaced,
/// first-line indents, 1-inch margins on US Letter. Each `#` heading starts
/// a new page (the opening title is exempt), so chapters paginate on their
/// own. Headings reset `text-indent` because they inherit the body's.
pub(crate) const MANUSCRIPT_STYLE: &str = "/* Manuscript — standard submission format: 11pt Courier, */\n/* double-spaced with indented paragraphs and 1-inch margins. */\nbody {\n  font-family: \"Courier New\", Courier, monospace;\n  color: #000000;\n  font-size: 11pt;\n  line-height: 2;\n  text-indent: 36pt;\n  margin-bottom: 0;\n}\nh1 {\n  font-size: 11pt;\n  font-weight: normal;\n  text-align: center;\n  text-indent: 0;\n  margin-bottom: 12pt;\n  break-before: always;\n}\nh2 {\n  font-size: 11pt;\n  font-weight: normal;\n  text-align: center;\n  text-indent: 0;\n  margin-bottom: 12pt;\n}\nh3 {\n  font-size: 11pt;\n  font-weight: normal;\n  text-align: center;\n  text-indent: 0;\n  margin-bottom: 12pt;\n}\na {\n  color: #000000;\n}\nblockquote {\n  margin-left: 36pt;\n  margin-right: 36pt;\n  text-indent: 0;\n}\npre {\n  font-size: 11pt;\n  text-indent: 0;\n}\n@page {\n  size: letter;\n  margin: 1in;\n}\n";

/// Student — MLA-style paper: 12pt Times New Roman, double-spaced,
/// first-line indents, 1-inch margins on US Letter.
pub(crate) const STUDENT_STYLE: &str = "/* Student — MLA-style paper: 12pt Times New Roman, */\n/* double-spaced with indented paragraphs and 1-inch margins. */\nbody {\n  font-family: \"Times New Roman\", Times, serif;\n  color: #000000;\n  font-size: 12pt;\n  line-height: 2;\n  text-indent: 36pt;\n  margin-bottom: 0;\n}\nh1 {\n  font-size: 12pt;\n  font-weight: normal;\n  text-align: center;\n  text-indent: 0;\n  margin-bottom: 12pt;\n}\nh2 {\n  font-size: 12pt;\n  font-weight: bold;\n  text-align: left;\n  text-indent: 0;\n  margin-bottom: 12pt;\n}\nh3 {\n  font-size: 12pt;\n  font-weight: bold;\n  text-align: left;\n  text-indent: 0;\n  margin-bottom: 12pt;\n}\na {\n  color: #000000;\n}\nblockquote {\n  margin-left: 36pt;\n  text-indent: 0;\n  line-height: 2;\n}\npre {\n  font-size: 12pt;\n  text-indent: 0;\n}\n@page {\n  size: letter;\n  margin: 1in;\n}\n";

/// Paperback Novel — justified serif pages with first-line indents on a
/// 5.5 x 8.5 inch trade paperback sheet. Each `#` chapter title starts a
/// new page (the opening title is exempt).
pub(crate) const PAPERBACK_STYLE: &str = "/* Paperback Novel — justified serif pages with first-line */\n/* indents on a 5.5 x 8.5 inch trade paperback sheet. */\nbody {\n  font-family: Georgia, \"Times New Roman\", serif;\n  color: #1a1a1a;\n  font-size: 11pt;\n  line-height: 1.5;\n  text-align: justify;\n  text-indent: 18pt;\n  margin-bottom: 0;\n}\nh1 {\n  font-size: 16pt;\n  font-weight: normal;\n  text-align: center;\n  text-indent: 0;\n  margin-bottom: 18pt;\n  break-before: always;\n}\nh2 {\n  font-size: 13pt;\n  font-weight: bold;\n  text-align: center;\n  text-indent: 0;\n  margin-bottom: 12pt;\n}\nh3 {\n  font-size: 11pt;\n  font-weight: bold;\n  text-align: center;\n  text-indent: 0;\n  margin-bottom: 12pt;\n}\na {\n  color: #1a1a1a;\n}\nblockquote {\n  font-style: italic;\n  margin-left: 18pt;\n  margin-right: 18pt;\n  text-indent: 0;\n}\npre {\n  font-family: \"Courier New\", Courier, monospace;\n  font-size: 9.5pt;\n  text-indent: 0;\n}\n@page {\n  size: 5.5in 8.5in;\n  margin: 0.75in;\n}\n";

/// Built-in virtual styles: always available, never files, edited as copies.
/// "Built-in" (the default look, empty CSS) is handled separately.
pub(crate) const VIRTUAL_STYLES: [(&str, &str); 4] = [
    ("Manuscript", MANUSCRIPT_STYLE),
    ("Paperback Novel", PAPERBACK_STYLE),
    ("Professional", PROFESSIONAL_STYLE),
    ("Student", STUDENT_STYLE),
];

/// The CSS for a virtual style, if `name` is one.
pub(crate) fn virtual_style_css(name: &str) -> Option<&'static str> {
    VIRTUAL_STYLES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, css)| *css)
}

/// Names that can never be saved files: the default look plus the virtuals.
pub(crate) fn is_reserved_style(name: &str) -> bool {
    name == "Built-in" || virtual_style_css(name).is_some()
}

impl WritingApp {
    pub(crate) fn styles_dir() -> Option<PathBuf> {
        Self::library_path()?
            .parent()
            .map(|d| d.join("ariadne-styles"))
    }

    /// Saved style names (file stems), sorted, for the export popover.
    /// Reserved names (the default look and the virtuals) are never files.
    /// Browser build: names come from the localStorage style map.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    pub(crate) fn list_styles() -> Vec<String> {
        #[cfg(target_arch = "wasm32")]
        {
            return crate::web::styles_list();
        }
        let mut names = Vec::new();
        if let Some(dir) = Self::styles_dir() {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) == Some("css") {
                        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                            if !is_reserved_style(stem) && !names.contains(&stem.to_string()) {
                                names.push(stem.to_string());
                            }
                        }
                    }
                }
            }
        }
        names.sort();
        names
    }

    /// A filesystem-safe style name: letters, digits, spaces, dashes.
    pub(crate) fn sanitize_style_name(name: &str) -> String {
        let mut out: String = name
            .trim()
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-' || *c == '_')
            .collect();
        while out.ends_with(['.', ' ']) {
            out.pop();
        }
        if out.chars().count() > 60 {
            out = out.chars().take(60).collect();
        }
        out
    }

    /// Unused file path for a style name, appending " 2", " 3", … on collision.
    pub(crate) fn style_path_for(dir: &std::path::Path, name: &str) -> PathBuf {
        let mut candidate = dir.join(format!("{name}.css"));
        let mut n = 2;
        while candidate.exists() {
            candidate = dir.join(format!("{name} {n}.css"));
            n += 1;
        }
        candidate
    }

    /// Make a style active by reading its file. Missing files fall back to
    /// the built-in style with a status note.
    /// Apply a style by name: a built-in, or a saved file (re-read so
    /// outside edits apply immediately).
    pub(crate) fn apply_named_style(&mut self, name: &str) {
        match name {
            "Built-in" => {
                self.export_css.clear();
                self.export_css_name = "Built-in".to_string();
                self.status = "Using the built-in style".to_string();
                self.save_library();
            }
            name if virtual_style_css(name).is_some() => {
                self.export_css = virtual_style_css(name).unwrap_or_default().to_string();
                self.export_css_name = name.to_string();
                self.status = format!("Using the {name} style");
                self.save_library();
            }
            _ => self.apply_style_file(name),
        }
    }

    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    pub(crate) fn apply_style_file(&mut self, name: &str) {
        // Browser build: styles live in the localStorage map.
        #[cfg(target_arch = "wasm32")]
        {
            match crate::web::styles_get(name) {
                Some(css) => {
                    self.export_css = css;
                    self.export_css_name = name.to_string();
                    self.status = format!("Using export style {name}");
                    self.save_library();
                }
                None => {
                    self.export_css.clear();
                    self.export_css_name = "Built-in".to_string();
                    self.status = format!("Style {name} is gone; using the built-in style");
                    self.save_library();
                }
            }
            return;
        }
        let Some(dir) = Self::styles_dir() else {
            return;
        };
        match std::fs::read_to_string(dir.join(format!("{name}.css"))) {
            Ok(css) => {
                self.export_css = css;
                self.export_css_name = name.to_string();
                self.status = format!("Using export style {name}");
                self.save_library();
            }
            Err(_) => {
                self.export_css.clear();
                self.export_css_name = "Built-in".to_string();
                self.status = format!("Style {name} is gone; using the built-in style");
                self.save_library();
            }
        }
    }

    /// Copy an outside `.css` file into the styles folder (deduped by name)
    /// and make it the active style.
    pub(crate) fn import_style_file(&mut self, path: &std::path::Path) {
        let Some(dir) = Self::styles_dir() else {
            return;
        };
        if std::fs::create_dir_all(&dir).is_err() {
            self.status = "Could not create the styles folder".to_string();
            return;
        }
        let stem = path
            .file_stem()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "style".to_string());
        let mut name = Self::sanitize_style_name(&stem);
        if name.is_empty() {
            self.status = "That file name is not usable as a style".to_string();
            return;
        }
        if is_reserved_style(&name) {
            name.push_str(" copy");
        }
        match std::fs::read_to_string(path) {
            Ok(css) => {
                let dest = Self::style_path_for(&dir, &name);
                let final_name = dest
                    .file_stem()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or(name);
                if std::fs::write(&dest, &css).is_err() {
                    self.status = "Could not import the style".to_string();
                    return;
                }
                self.export_css = css;
                self.export_css_name = final_name.clone();
                self.status = format!("Imported export style {final_name}");
                self.save_library();
            }
            Err(e) => self.status = format!("Could not read style: {e}"),
        }
    }

    /// Save style text under a name from the in-app editor. Returns false
    /// (leaving the editor open) when the name is unusable.
    /// Browser build: styles live in the localStorage map.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    pub(crate) fn save_style_from_editor(
        &mut self,
        name: &str,
        content: &str,
        is_new: bool,
    ) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            let name = Self::sanitize_style_name(name);
            if name.is_empty() {
                self.status = "Give the style a name first".to_string();
                return false;
            }
            if is_reserved_style(&name) {
                self.status = "That name is reserved for the built-in styles".to_string();
                return false;
            }
            let final_name = crate::web::styles_set_named(&name, content.to_string(), is_new);
            self.export_css = content.to_string();
            self.export_css_name = final_name.clone();
            self.status = format!("Saved export style {final_name}");
            self.save_library();
            return true;
        }
        let name = Self::sanitize_style_name(name);
        if name.is_empty() {
            self.status = "Give the style a name first".to_string();
            return false;
        }
        if is_reserved_style(&name) {
            self.status = "That name is reserved for the built-in styles".to_string();
            return false;
        }
        let Some(dir) = Self::styles_dir() else {
            return false;
        };
        if std::fs::create_dir_all(&dir).is_err() {
            self.status = "Could not create the styles folder".to_string();
            return false;
        };
        let dest = if is_new {
            Self::style_path_for(&dir, &name)
        } else {
            dir.join(format!("{name}.css"))
        };
        let final_name = dest
            .file_stem()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or(name);
        if std::fs::write(&dest, content).is_err() {
            self.status = "Could not save the style".to_string();
            return false;
        }
        self.export_css = content.to_string();
        self.export_css_name = final_name.clone();
        self.status = format!("Saved export style {final_name}");
        self.save_library();
        true
    }

    /// Delete a saved style file. Removing the active style falls back to
    /// the built-in style. Browser build: removes from the localStorage map.
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    pub(crate) fn remove_style(&mut self, name: &str) {
        #[cfg(target_arch = "wasm32")]
        {
            let removed = crate::web::styles_remove(name);
            if removed && self.export_css_name == name {
                self.export_css.clear();
                self.export_css_name = "Built-in".to_string();
            }
            self.status = if removed {
                format!("Removed style {name}")
            } else {
                format!("Could not remove style {name}")
            };
            self.save_library();
            return;
        }
        let removed = Self::styles_dir()
            .map(|dir| std::fs::remove_file(dir.join(format!("{name}.css"))).is_ok())
            .unwrap_or(false);
        if removed && self.export_css_name == name {
            self.export_css.clear();
            self.export_css_name = "Built-in".to_string();
        }
        self.status = if removed {
            format!("Removed style {name}")
        } else {
            format!("Could not remove style {name}")
        };
        self.save_library();
    }

    /// Re-read the active style from its file so outside edits apply on the
    /// next export. Falls back to the cached text when the file is gone.
    /// Browser build: the map is the source of truth, so just re-read it.
    pub(crate) fn refresh_active_style(&mut self) -> Option<String> {
        #[cfg(target_arch = "wasm32")]
        {
            if is_reserved_style(&self.export_css_name) {
                return None;
            }
            match crate::web::styles_get(&self.export_css_name) {
                Some(css) => {
                    self.export_css = css;
                    None
                }
                None => Some(format!(
                    "Style {} is missing; using its last saved text",
                    self.export_css_name
                )),
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if is_reserved_style(&self.export_css_name) {
                return None;
            }
            let path = Self::styles_dir()?.join(format!("{}.css", self.export_css_name));
            match std::fs::read_to_string(&path) {
                Ok(css) => {
                    self.export_css = css;
                    None
                }
                Err(_) => Some(format!(
                    "Style {} is missing; using its last saved text",
                    self.export_css_name
                )),
            }
        }
    }

    /// Pick a `.ttf`/`.otf`/`.ttc` file and remember it for PDF exports.
    /// Attached fonts win over installed ones with the same family name.
    pub(crate) fn attach_font_file(&mut self) {
        #[cfg(feature = "dialogs")]
        {
            self.dialogs.ask(
                craft_dialogs::FileDialog::open().filter("Fonts", &["ttf", "otf", "ttc"]),
                PendingDialog::AttachFont,
            );
        }
        #[cfg(not(feature = "dialogs"))]
        {
            self.status = "Attaching a font needs the dialogs feature".to_string();
        }
    }
}
