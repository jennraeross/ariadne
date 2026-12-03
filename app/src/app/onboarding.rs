//! The style-guide sheet and presentation demo every library gets, and
//! their versioned refreshes.
//!
//! Each `ensure_style_guide_vN` upgrades an older guide in place exactly
//! once; the sheet is user-editable afterwards, so history is append-only.

use crate::{new_sheet_id, Section, Sheet, SystemTime, WritingApp};

impl WritingApp {
    /// A fresh guide sheet for the given group.
    pub(crate) fn export_style_guide_sheet(group: Option<usize>) -> Sheet {
        Sheet {
            section: Section::Documents,
            id: new_sheet_id(),
            conflict_of: None,
            content: Self::EXPORT_STYLE_GUIDE.to_string(),
            group,
            trashed: false,
            material: false,
            favorite: false,
            keywords: Vec::new(),
            modified: SystemTime::now(),
        }
    }

    /// Add the style guide to libraries that predate it. Deleting the guide
    /// is respected: the flag stays set, so this only ever adds it once.
    pub(crate) fn ensure_style_guide(&mut self) -> bool {
        if self.style_guide_added {
            return false;
        }
        self.style_guide_added = true;
        self.style_guide_version = Self::STYLE_GUIDE_VERSION;
        let group = if self.groups.is_empty() {
            None
        } else {
            Some(self.first_documents_group().min(self.groups.len() - 1))
        };
        self.sheets.push(Self::export_style_guide_sheet(group));
        true
    }

    /// A fresh presentation demo sheet for the first Documents group.
    pub(crate) fn present_demo_sheet(group: Option<usize>) -> Sheet {
        Sheet {
            section: Section::Documents,
            id: new_sheet_id(),
            conflict_of: None,
            content: Self::PRESENT_DEMO.to_string(),
            group,
            trashed: false,
            material: false,
            favorite: false,
            keywords: Vec::new(),
            modified: SystemTime::now(),
        }
    }

    /// Add the presentation demo to libraries that predate it. Deleting the
    /// demo is respected: the flag stays set, so this only ever adds it
    /// once. Matches by title so a user-renamed copy is never duplicated.
    pub(crate) fn ensure_present_demo(&mut self) -> bool {
        if self.present_demo_added {
            return false;
        }
        self.present_demo_added = true;
        if self
            .sheets
            .iter()
            .any(|s| Self::inferred_title(&s.content) == "Write First, Present Later")
        {
            // Already present under its own title (e.g. pasted by hand):
            // claim it without duplicating. The flag flip is a change, so
            // the caller persists it.
            return true;
        }
        let group = if self.groups.is_empty() {
            None
        } else {
            Some(self.first_documents_group().min(self.groups.len() - 1))
        };
        self.sheets.push(Self::present_demo_sheet(group));
        true
    }

    /// Bring a revision-0/1 guide up to date. Only the known v1 lines are
    /// touched, so anything the person added or reworded is preserved. Any
    /// v1 line they already edited themselves is left alone.
    pub(crate) fn ensure_style_guide_v2(&mut self) -> bool {
        if self.style_guide_version >= 2 {
            return false;
        }
        self.style_guide_version = 2;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let v1_pdf = "Those formats always use Helvetica (code in Courier), so `font-family` is ignored there.";
            if sheet.content.contains(v1_pdf) {
                sheet.content = sheet.content.replace(
                v1_pdf,
                "PDF matches your family to its closest built-in font (Helvetica, Times, or Courier); Word and Rich Text use the named font directly, falling back to their defaults when it is not installed.",
            );
            }
            let v1_prop = "- `font-style` — `italic` (or `oblique`).\n";
            let v2_prop = "- `font-family` — one family or a stack such as `Georgia, serif`. HTML and ePub use it verbatim; PDF uses the closest built-in match; Word and Rich Text request the named font.\n";
            if sheet.content.contains(v1_prop) && !sheet.content.contains(v2_prop) {
                sheet.content = sheet
                    .content
                    .replace(v1_prop, &format!("{v1_prop}{v2_prop}"));
            }
            let v1_ex = "  color: #222233;\n  font-size: 14px;\n  line-height: 1.7;\n";
            if sheet.content.contains(v1_ex)
                && !sheet.content.contains("font-family: Georgia, serif;")
            {
                sheet.content = sheet.content.replace(
                v1_ex,
                "  color: #222233;\n  font-size: 14px;\n  font-family: Georgia, serif;\n  line-height: 1.7;\n",
            );
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-2 (or older) guide up to the font-sourcing revision.
    /// Like the v2 refresh, only known lines are touched.
    pub(crate) fn ensure_style_guide_v3(&mut self) -> bool {
        if self.style_guide_version >= 3 {
            return false;
        }
        self.style_guide_version = 3;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let anchor =
                "The loaded style is saved with your library and stays active across restarts.\n";
            let section = "\n## Where export fonts come from\n\n- **Built in.** PDF always has Helvetica, Times, and Courier; Word and Rich Text fall back to their defaults.\n- **Installed on this computer.** If your stylesheet names a font you have installed — `font-family: Georgia` — exports use it automatically. PDF embeds just the glyphs it needs; Word and Rich Text refer to the font by name. Bold text picks the bold variant when the family has one, and otherwise renders in the regular face.\n- **Attached by you.** In the export menu, `Attach font file…` picks a `.ttf`, `.otf`, or `.ttc` file — for example a brand font that is not installed. Attached fonts win over installed ones with the same name. They are remembered by location: if the file moves, exports fall back with a status note.\n";
            if sheet.content.contains(anchor)
                && !sheet.content.contains("## Where export fonts come from")
            {
                sheet.content = sheet.content.replace(anchor, &format!("{anchor}{section}"));
            }
            let tip_anchor = "- If an export looks unstyled, check the menu shows your style name — `Use built-in style` resets it.\n";
            let tip = "- Attached font files are remembered by location: prefer installed fonts when you share a stylesheet.\n";
            if sheet.content.contains(tip_anchor) && !sheet.content.contains(tip) {
                sheet.content = sheet
                    .content
                    .replace(tip_anchor, &format!("{tip_anchor}{tip}"));
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-3 (or older) guide up to the `@page` revision. Like
    /// the earlier refreshes, only known lines are touched.
    pub(crate) fn ensure_style_guide_v4(&mut self) -> bool {
        if self.style_guide_version >= 4 {
            return false;
        }
        self.style_guide_version = 4;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let anchor = "Anything else you write still applies to HTML and ePub exports.\n";
            let section = "\n## Page size and margins (`@page`)\n\nPDF, Word, and Rich Text are paged formats, and `@page` controls their sheets:\n\n```css\n@page {\n  size: A4;\n  margin: 2cm;\n}\n```\n\n- `size` — a named size (`A5`, `A4`, `A3`, `B5`, `B4`, `letter`, `legal`, `ledger`), optionally followed by `portrait` or `landscape` (`size: A4 landscape`), or one or two lengths (`size: 8.5in 11in`). Without one, PDF uses A4 and Word uses Letter.\n- `margin` — one to four lengths, like normal CSS (`margin: 2cm` sets all sides; `margin: 1in 2cm` sets vertical and horizontal). `margin-top`, `margin-right`, `margin-bottom`, and `margin-left` override individual sides. Lengths accept `pt`, `px`, `in`, `cm`, `mm`, or a bare number (points). Sides you leave out keep each format's default.\n- Only the plain `@page` rule is read. Named pages such as `@page :first` are ignored for now, as are margin boxes (`@top-center` and friends). `@page` does nothing for HTML and ePub.\n";
            if sheet.content.contains(anchor) && !sheet.content.contains("## Page size and margins")
            {
                sheet.content = sheet.content.replace(anchor, &format!("{anchor}{section}"));
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-4 (or older) guide up to the indents-and-breaks
    /// revision. Like the earlier refreshes, only known lines are touched.
    pub(crate) fn ensure_style_guide_v5(&mut self) -> bool {
        if self.style_guide_version >= 5 {
            return false;
        }
        self.style_guide_version = 5;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let anchor = "- `font-family` — one family or a stack such as `Georgia, serif`. HTML and ePub use it verbatim; PDF uses the closest built-in match; Word and Rich Text request the named font.\n";
            let section = "- `text-indent` — first-line indent, e.g. `2em`. Negative values make hanging indents.\n- `margin-left`, `margin-right` — indent a whole block from the sides, e.g. `margin-left: 72pt`. (On `@page` these set page margins instead.)\n- `break-before`, `break-after` — `always` starts a new page before or after the block (`page-break-before` and `page-break-after` also work).\n";
            if sheet.content.contains(anchor) && !sheet.content.contains("- `text-indent`") {
                sheet.content = sheet.content.replace(anchor, &format!("{anchor}{section}"));
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring older guides up to the images revision. Like the earlier
    /// refreshes, only known lines are touched.
    pub(crate) fn ensure_style_guide_v6(&mut self) -> bool {
        if self.style_guide_version >= 6 {
            return false;
        }
        self.style_guide_version = 6;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let anchor = "- **Attached by you.** In the export menu, `Attach font file…` picks a `.ttf`, `.otf`, or `.ttc` file — for example a brand font that is not installed. Attached fonts win over installed ones with the same name. They are remembered by location: if the file moves, exports fall back with a status note.\n";
            let section = "\n## Images\n\nPut an image on its own line like this:\n\n`![A red sunset](attachment:abc123)`\n\n- Drag and drop image files onto the window to attach them. The app copies the file into its library folder and inserts the reference for you.\n- Attached files stay on your machine; sharing a sheet only shares the `attachment:` reference, which breaks elsewhere.\n- A plain path works too (`![Alt](./photo.png)` resolves next to the library, absolute paths and `file://` URLs work as well), and web addresses (`https://…`) work in HTML and the preview.\n- Only PNG, JPEG, and GIF files are supported. Anything else is skipped with a status note, as are images whose files go missing.\n- In the editor, image lines stay as text; they render as pictures in the preview and in exports. Missing images show their alt text instead.\n";
            if sheet.content.contains(anchor) && !sheet.content.contains("## Images\n") {
                sheet.content = sheet.content.replace(anchor, &format!("{anchor}{section}"));
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-6 (or older) guide up to the style-files revision.
    /// Like the earlier refreshes, only known lines are touched.
    pub(crate) fn ensure_style_guide_v7(&mut self) -> bool {
        if self.style_guide_version >= 7 {
            return false;
        }
        self.style_guide_version = 7;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let anchor = "## Loading a stylesheet\n\n1. Click the share/export button in the top bar.\n2. The menu shows the active style — `Style: Built-in` until you load one.\n3. Choose `Load style (.css)…` and pick a `.css` file.\n4. Export as usual. The style applies to every export until you change it.\n5. Choose `Use built-in style` to go back to the default look.\n\nThe loaded style is saved with your library and stays active across restarts.\n";
            let section = "## Managing styles\n\nExport styles live as `.css` files in the app's styles folder, so they survive restarts and can be edited in any text editor.\n\n1. Click the share/export button in the top bar.\n2. The menu shows the active style — `Style: Built-in` until you pick one — followed by every saved style. A filled dot marks the active one; opening it offers Apply, Edit, and Remove.\n3. `＋ New style…` starts one from a starter template: name it, write CSS, Save. `Edit…` on a style opens the same editor; Save writes it back.\n4. `Load style (.css)…` imports a file from anywhere into the styles folder.\n5. `Remove` deletes a style file for good; removing the active style returns to Built-in.\n6. Export as usual. The active style applies to every export until you change it.\n\nEditing a `.css` file by hand works too: the app re-reads the active style on every export, so outside edits take effect immediately — no need to re-apply.\n";
            if sheet.content.contains(&anchor) {
                sheet.content = sheet.content.replace(&anchor, &section);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-7 (or older) guide up to the style-files revision:
    /// built-in styles are documented and the stale `Use built-in style`
    /// tip is fixed. Like the earlier refreshes, only known lines change.
    pub(crate) fn ensure_style_guide_v8(&mut self) -> bool {
        if self.style_guide_version >= 8 {
            return false;
        }
        self.style_guide_version = 8;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let anchor = "2. The menu shows the active style — `Style: Built-in` until you pick one — followed by every saved style. A filled dot marks the active one; opening it offers Apply, Edit, and Remove.\n";
            let section = "2. The menu shows the active style — `Style: Built-in` until you pick one — followed by every saved style. A filled dot marks the active one; opening it offers Apply, Edit, and Remove.\n3. Two styles are always available: Built-in (the default look) and Professional (a clean, sans-serif theme). Professional's submenu offers `Edit as copy`, which opens it in the editor under a new name, ready to customize.\n";
            if sheet.content.contains(anchor) && !sheet.content.contains("Edit as copy") {
                sheet.content = sheet.content.replace(anchor, &section);
                // Renumber the steps that followed the insertion.
                sheet.content = sheet.content.replace(
                    "3. `＋ New style…` starts one",
                    "4. `＋ New style…` starts one",
                );
                sheet.content = sheet.content.replace(
                    "4. `Load style (.css)…` imports",
                    "5. `Load style (.css)…` imports",
                );
                sheet.content = sheet.content.replace(
                    "5. `Remove` deletes a style file for good",
                    "6. `Remove` deletes a style file for good",
                );
                sheet.content = sheet
                    .content
                    .replace("6. Export as usual.", "7. Export as usual.");
            }
            let old_tip = "- If an export looks unstyled, check the menu shows your style name — `Use built-in style` resets it.\n";
            let new_tip = "- If an export looks unstyled, check the menu shows your style name — re-apply it, or pick Built-in to reset.\n";
            if sheet.content.contains(old_tip) {
                sheet.content = sheet.content.replace(old_tip, new_tip);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-8 (or older) guide up to the export-popover
    /// revision: the Managing-styles steps describe the popover's Style and
    /// Format dropdowns plus Preview / Save / Share. Only known lines change.
    pub(crate) fn ensure_style_guide_v9(&mut self) -> bool {
        if self.style_guide_version >= 9 {
            return false;
        }
        self.style_guide_version = 9;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let anchor = "1. Click the share/export button in the top bar.\n";
            let section = "1. Click the share/export button in the top bar to open the Export popover.\n2. Pick a style from the Style dropdown — Built-in (the default look), Professional (a clean, sans-serif theme), or any saved style.\n3. Manage styles under the dropdown: `＋ New` starts one from a starter template (name it, write CSS, Save); `Edit` opens the active style in the same editor (Professional opens as a copy under a new name, ready to customize); `Import…` copies a `.css` file from anywhere into the styles folder; `Remove` deletes the active style file for good, returning to Built-in.\n4. Pick a file format from the Format dropdown.\n5. `Preview` shows the output before saving (full text for Markdown, web pages, and Rich Text; a summary for PDF, Word, and ePub) with Save, Open, and Copy actions. `Save…` writes the export to a file. `Share` opens it with the default app.\n";
            if sheet.content.contains(anchor)
                && !sheet.content.contains("to open the Export popover")
            {
                // Drop every old numbered step (2.–7.) that followed the anchor.
                let mut lines: Vec<&str> = sheet.content.lines().collect();
                let mut out: Vec<String> = Vec::with_capacity(lines.len() + 4);
                let mut skipping = false;
                for line in lines.drain(..) {
                    if line == "1. Click the share/export button in the top bar." {
                        out.push(section.trim_end().to_string());
                        skipping = true;
                        continue;
                    }
                    if skipping {
                        // Old steps start with "N. "; the paragraph after them
                        // ("Editing a `.css` file…") ends the run.
                        if line.len() > 3
                            && line.as_bytes()[0].is_ascii_digit()
                            && line.as_bytes()[1] == b'.'
                            && line.as_bytes()[2] == b' '
                        {
                            continue;
                        }
                        skipping = false;
                    }
                    out.push(line.to_string());
                }
                sheet.content = out.join("\n");
                if !sheet.content.ends_with('\n') {
                    sheet.content.push('\n');
                }
            }
            let old_font = "In the export menu, `Attach font file…` picks";
            let new_font = "In the export popover, `Attach…` picks";
            if sheet.content.contains(old_font) {
                sheet.content = sheet.content.replace(old_font, new_font);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-9 (or older) guide up to the rendered-preview
    /// revision: the Preview step describes the live page rendering and the
    /// estimated page breaks for PDF and Word. Only known lines change.
    pub(crate) fn ensure_style_guide_v10(&mut self) -> bool {
        if self.style_guide_version >= 10 {
            return false;
        }
        self.style_guide_version = 10;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let old = "5. `Preview` shows the output before saving (full text for Markdown, web pages, and Rich Text; a summary for PDF, Word, and ePub) with Save, Open, and Copy actions. `Save…` writes the export to a file. `Share` opens it with the default app.\n";
            let new = "5. `Preview` renders the styled document as it will look: a single page for web pages, or full pages with estimated breaks for PDF and Word (from your `@page` size and margins, plus any `break-before`/`break-after` rules). Markdown and Rich Text show source text, ePub a summary. `Save…` writes the export to a file. `Share` opens it with the default app.\n";
            if sheet.content.contains(old) {
                sheet.content = sheet.content.replace(old, new);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-10 (or older) guide up to the per-format preview
    /// revision: the Preview step notes that quotes, code, rules, links,
    /// and images render the way each format exports them, on true page
    /// margins. Only known lines change.
    pub(crate) fn ensure_style_guide_v11(&mut self) -> bool {
        if self.style_guide_version >= 11 {
            return false;
        }
        self.style_guide_version = 11;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let old = "5. `Preview` renders the styled document as it will look: a single page for web pages, or full pages with estimated breaks for PDF and Word (from your `@page` size and margins, plus any `break-before`/`break-after` rules). Markdown and Rich Text show source text, ePub a summary.";
            let new = "5. `Preview` renders the styled document as it will look: a single page for web pages, or full pages with estimated breaks for PDF and Word (from your `@page` size and margins, plus any `break-before`/`break-after` rules). The preview follows each format: web pages show quote borders, shaded code, and linked text, while PDF and Word show plain paragraphs, `---` rules, per-line code, and print-sized images within the true page margins. Markdown and Rich Text show source text, ePub a summary.";
            if sheet.content.contains(old) {
                sheet.content = sheet.content.replace(old, new);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-11 (or older) guide up to the live-window preview
    /// revision: the Preview step opens a separate window that refreshes as
    /// you edit, with Save / Open / Copy acting on the current content.
    /// Only known lines change.
    pub(crate) fn ensure_style_guide_v12(&mut self) -> bool {
        if self.style_guide_version >= 12 {
            return false;
        }
        self.style_guide_version = 12;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let old = "5. `Preview` renders the styled document as it will look: a single page for web pages, or full pages with estimated breaks for PDF and Word (from your `@page` size and margins, plus any `break-before`/`break-after` rules).";
            let new = "5. `Preview` opens the export in a separate live window you can snap beside the app: a single page for web pages, or full pages with estimated breaks for PDF and Word (from your `@page` size and margins, plus any `break-before`/`break-after` rules). It refreshes as you edit, restyle, or switch formats.";
            if sheet.content.contains(old) {
                sheet.content = sheet.content.replace(old, new);
            }
            let old_tail = "Markdown and Rich Text show source text, ePub a summary. `Save…` writes the export to a file. `Share` opens it with the default app.";
            let new_tail = "Markdown and Rich Text show source text, ePub a summary. `Save…`, `Open`, and `Copy` act on the current content.";
            if sheet.content.contains(old_tail) {
                sheet.content = sheet.content.replace(old_tail, new_tail);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-12 (or older) guide up to the two-pane popover
    /// revision: the Managing-styles steps describe the style list and the
    /// format grid with its preview/save/share icons instead of dropdowns.
    /// Only known lines change.
    pub(crate) fn ensure_style_guide_v13(&mut self) -> bool {
        if self.style_guide_version >= 13 {
            return false;
        }
        self.style_guide_version = 13;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let old_style = "2. Pick a style from the Style dropdown — Built-in (the default look), Professional (a clean, sans-serif theme), or any saved style.\n";
            let new_style = "2. Pick a style from the style list on the left — Built-in (the default look), Professional (a clean, sans-serif theme), or any saved style.\n";
            if sheet.content.contains(old_style) {
                sheet.content = sheet.content.replace(old_style, new_style);
            }
            let old_manage = "3. Manage styles under the dropdown: `＋ New` starts one from a starter template (name it, write CSS, Save); `Edit` opens the active style in the same editor (Professional opens as a copy under a new name, ready to customize); `Import…` copies a `.css` file from anywhere into the styles folder; `Remove` deletes the active style file for good, returning to Built-in.\n";
            let new_manage = "3. Manage styles under the list: `Create New Style` starts one from a starter template (name it, write CSS, Save); the icon buttons edit the active style in the same editor (Professional opens as a copy under a new name, ready to customize), import a `.css` file from anywhere into the styles folder, or delete the active style file for good, returning to Built-in.\n";
            if sheet.content.contains(old_manage) {
                sheet.content = sheet.content.replace(old_manage, new_manage);
            }
            let old_format = "4. Pick a file format from the Format dropdown.\n";
            let new_format = "4. Pick a file format from the format grid on the right. The icons at the bottom preview the export, save it to a file, or share it (open with the default app).\n";
            if sheet.content.contains(old_format) {
                sheet.content = sheet.content.replace(old_format, new_format);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-13 (or older) guide up to the five-built-in
    /// revision: the Managing-styles steps list Manuscript, Student, and
    /// Paperback Novel alongside Professional, and editing notes cover
    /// built-in styles in general instead of Professional alone.
    /// Only known lines change.
    pub(crate) fn ensure_style_guide_v14(&mut self) -> bool {
        if self.style_guide_version >= 14 {
            return false;
        }
        self.style_guide_version = 14;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let old_style = "2. Pick a style from the style list on the left — Built-in (the default look), Professional (a clean, sans-serif theme), or any saved style.\n";
            let new_style = "2. Pick a style from the style list on the left — Built-in (the default look), Manuscript (11pt Courier, double-spaced), Student (12pt Times, double-spaced), Paperback Novel (justified serif for print), Professional (a clean, sans-serif theme), or any saved style.\n";
            if sheet.content.contains(old_style) {
                sheet.content = sheet.content.replace(old_style, new_style);
            }
            let old_manage = "3. Manage styles under the list: `Create New Style` starts one from a starter template (name it, write CSS, Save); the icon buttons edit the active style in the same editor (Professional opens as a copy under a new name, ready to customize), import a `.css` file from anywhere into the styles folder, or delete the active style file for good, returning to Built-in.\n";
            let new_manage = "3. Manage styles under the list: `Create New Style` starts one from a starter template (name it, write CSS, Save); the icon buttons edit the active style in the same editor (each built-in style opens as a copy under a new name, ready to customize), import a `.css` file from anywhere into the styles folder, or delete the active style file for good, returning to Built-in.\n";
            if sheet.content.contains(old_manage) {
                sheet.content = sheet.content.replace(old_manage, new_manage);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }

    /// Bring a revision-14 (or older) guide up to the drag-and-drop images
    /// revision: the Images section no longer names the removed paperclip
    /// button. Only known lines change.
    pub(crate) fn ensure_style_guide_v15(&mut self) -> bool {
        if self.style_guide_version >= 15 {
            return false;
        }
        self.style_guide_version = 15;
        for sheet in self.sheets.iter_mut() {
            if Self::inferred_title(&sheet.content) != "Export Style Guide" {
                continue;
            }
            let before = sheet.content.len();
            let old_attach = "- Click the paperclip button in the top bar and pick a file to attach it. The app copies the file into its library folder and inserts the reference for you.\n";
            let new_attach = "- Drag and drop image files onto the window to attach them. The app copies the file into its library folder and inserts the reference for you.\n";
            if sheet.content.contains(old_attach) {
                sheet.content = sheet.content.replace(old_attach, new_attach);
            }
            if sheet.content.len() != before {
                sheet.modified = SystemTime::now();
            }
        }
        true
    }
}
