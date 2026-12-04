# Splitting `app/src/main.rs`

A plan for breaking the 44,553-line `main.rs` into files that match how Ariadne
is built. Line numbers below are from `2a26ca4` and are only a map; they will
drift as soon as step 1 lands.

## Where the file stands

| Part | Lines |
| --- | --- |
| Entry points (`main`, `main_web`, `main_native`) | 160 |
| Data model + theme + export types (no `WritingApp`) | ~4,300 |
| `impl WritingApp` — first block (app logic) | 22,740 |
| `impl WritingApp` — presentation | 3,380 |
| `impl WritingApp` — dashboard / keywords / style panel | 1,990 |
| `impl eframe::App` — `on_exit`, `raw_input_hook`, `ui()` | 2,280 |
| `#[cfg(test)] mod tests` | 9,730 |

Inside that: 87 top-level structs/enums, 831 methods on `WritingApp`, and nine
thousand lines of tests. The file is not disorganised — the ordering is
coherent — it is simply holding seven subsystems at once.

## Hard constraints

1. **Field privacy.** `WritingApp`'s 164 fields are private, and tests and
   several helper constructors build it with struct literals. An
   `impl WritingApp` block can only touch those fields from the module that
   defines the struct or a descendant of it.
   *Recommended:* make the fields `pub(crate)` in one mechanical commit. It is
   a single-binary crate; this buys a flat module tree with no nesting rules.
   *Alternative:* define the struct in `src/app/mod.rs` and nest every file
   that holds methods (and the tests) under `app/`.
2. **No behaviour change.** Every step is a verbatim move plus imports. No
   renaming, no reformatting, no "while I'm here" fixes. Reformat only after a
   file is moved and only if the repo was already `cargo fmt` clean.
3. **`cfg` blocks move with their code.** `target_arch = "wasm32"` branches,
   `feature = "dialogs"`, and `ARIADNE_SCREENSHOT_*` handling must stay
   byte-for-byte identical. The web/native split in `main.rs` stays together.
4. **Free items need imports; methods do not.** Inherent `impl` blocks are
   global, so moving methods costs nothing at call sites. Free functions,
   consts (`VIRTUAL_STYLES`, `PROOF_LANGUAGES`, `GROUP_ICONS`, …) and statics
   need `use crate::…` in each new file and at their old call sites.

## Target tree

```
src/
  main.rs                  10   binary entry point (`ariadne::run()`)
  lib.rs                  253   mod list, re-exports, run(), web/native startup
  app/
    mod.rs                950   WritingApp struct, new(), defaults, small glue
    frame.rs             2280   eframe::App, raw input hook, frame skeleton
    library.rs           1420   groups, sheets, trash, templates, drag/drop order
    selection.rs          490   multi-select, navigation, remap after delete
    stats.rs              370   word counts, progress ring, daily goals
    onboarding.rs         535   style-guide + presentation-demo seeding
    grammar.rs            556   Harper/Hunspell integration, underlines, fixes
    storage.rs            756   data dirs, atomic writes, iCloud mirrors
    saveload.rs          1045   save, load, merge, migrations
    conflicts.rs          523   duplicate detection, conflict resolution
    sync.rs               300   background sync + gdrive glue
    history.rs            605   snapshots, restore, history sidebar
    prefs.rs              123   scale, scroll speed, update checks
    editing.rs           1080   markup commands, body editor, list keys
    find.rs               743   find/replace, find bar
    menus.rs              539   command palette, zen/revision modes
    search.rs             209   search popup
    links.rs              243   internal links, backlinks, outline
    images.rs             586   attachments, clipboard, drag-drop decode
    import.rs             283   drops, manuscript import, dialogs
    dashboard.rs         1630   dashboard panels
    settings.rs          1215   settings + modals
    theme_editor.rs       329
    keywords.rs           361
    export_ui.rs         1373   export popover, preview window, share
    preview_render.rs    1000   paginated live preview
    archive.rs            640   project archive zip in/out
    present_images.rs     221   slide image decode workers
  model/
    sheet.rs              326   Sheet, Section, Group, ids, drop zones
    library.rs            190   SavedLibrary (on-disk form)
    editor.rs             224   ExportFormat, PreviewDoc, OutlineEntry, caches
    templates.rs          200   starter projects
  theme/
    mod.rs                810   AppTheme, ThemePalette, ResolvedTheme
    desktop.rs            117   Omarchy / desktop theme detection
    export.rs             950   ExportTheme, ElStyle, PageStyle, PDF types
  state/
    window.rs              88   WindowState
    workers.rs            310   worker handles, status enums, spell dialects
  editor/
    blocks.rs             197   Block model + parser
    math.rs               387   LaTeX → unicode
    tables.rs             454   table parse/edit/editor UI
    layouter.rs           540   markdown layouter for the editor
  present/
    mod.rs                500   slide cache, transport, colours
    render.rs            1100   slide layout + painting
    console.rs           1500   presenter console, strip, style sidebar
  export/
    markdown.rs           110   markdown + block extraction (export_blocks)
    html.rs               224
    rtf.rs                450
    pdf.rs                920   layout + krilla render + legacy renderer
    present_pdf.rs        538
    pptx.rs               902
    docx.rs               525   craft-wordmodel document builders
    epub.rs               156
    styles.rs             324   CSS style files, VIRTUAL_STYLES
    worker.rs             546   export jobs, worker apps, file writing
  fonts.rs                393   fontdb, system + attached fonts
  ui/color.rs             191   contrast helpers, MergeReport, row label
  tests/                 9735   split by topic alongside the modules
```

Every file lands between roughly 100 and 1,500 lines. The four biggest
(`frame.rs`, `present/console.rs`, `dashboard.rs`, `export_ui.rs`) get a second
pass once the first split is stable — `ui()` alone is 2,200 lines and wants its
own header/sidebar/editor/status decomposition.

## What moves where

### Pure leaves (no `WritingApp`)

These are the cheapest and go first; nothing depends on them by position.

| Lines | Content | Destination |
| --- | --- | --- |
| 160–485 | `Sheet`, `Section`, `Group`, `GroupSort`, `GroupStyle`, `Tombstone`, `DropZone`, `SmartFilter`, `SidebarSelection`, `PendingDialog`, `DroppedKind`, id helpers, group icons/colours | `model/sheet.rs` |
| 1637–1826 | `SavedLibrary` | `model/library.rs` |
| 1413–1636 | `ExportFormat` + impl, `FocusScope`, `PaneFocus`, `PreviewDoc`, `OutlineEntry`, `MarkupKind`, `ReviewFilter`, `Snapshot`, `PreviewCache`, `PreviewItem` | `model/editor.rs` |
| 2061–2260 | `ProjectTemplate` and the starter library | `model/templates.rs` |
| 486–602 | desktop theme probe, `omarchy_palette`, `mix_rgb` | `theme/desktop.rs` |
| 603–1412 | `AppTheme`, `ThemePalette`, `ResolvedTheme` | `theme/mod.rs` |
| 3287–4240 | `ElStyle`, `PageStyle`, `ExportTheme`, `PdfFamily`, `Pdf*` types | `theme/export.rs` |
| 2261–2348 | `WindowState` | `state/window.rs` |
| 2745–3054 | `GdriveSync`, `SettingsTab`, `FindUndo`, `PaletteCommand`, `UpdateState`, `SpellDialect`, `GrammarState` + worker types | `state/workers.rs` |
| 4239–4429 | contrast/tint helpers, `full_width_row`, `MergeReport` | `ui/color.rs` |
| 1827–2060 | date parsing/formatting, defaults, `KeywordStyle`, style template consts | `model/` + `theme/` as appropriate |
| 13131–14132 | `Block` construction, math, tables | `editor/{blocks,math,tables}.rs` |
| 11366–11905 | `markdown_layouter` | `editor/layouter.rs` |
| 14133–14598 | export block extraction, slides-from-content, TOC, spans | `export/markdown.rs` |
| 16171–16563 | font loading, system font db, attached faces | `fonts.rs` |
| 20037–20360 | style files, `VIRTUAL_STYLES`, built-in templates | `export/styles.rs` |

### Export pipeline

Straight cuts, in dependency order: `styles` → `markdown` → `html` → `rtf` →
`pdf` (+ `pdf_types`) → `present_pdf` → `pptx` → `docx` (all the `craft_*`
builders) → `epub` → `worker` (job channels, `worker_app_base`,
`present_export_worker_app`, file writing). After this main.rs holds only the
app.

### Presentation

`present/mod.rs` (ids, caches, transport, colour parsing), `present/render.rs`
(`render_slide`, text blocks, image grid, missing images),
`present/console.rs` (console body, stage, sidebar, style, filmstrip, cards).
Present *export* stays in `export/`.

### `WritingApp` feature methods

The first impl block (4430–27171) splits along the clusters already visible in
the method order:

| Lines | Methods | Destination |
| --- | --- | --- |
| 4430–4975 | `new` | `app/mod.rs` |
| 4976–5341 | `counts`, sheet metrics/titles/links, `progress_ring` | `app/stats.rs` |
| 5342–5876 | `ensure_style_guide` v1–v15, `ensure_present_demo` | `app/onboarding.rs` |
| 5877–7300 | groups, sorting, nesting, `create_sheet`, trash, drop zones | `app/library.rs` |
| 7298–7580 | editor targets, split pane | `app/selection.rs` |
| 7575–8130 | grammar check, worker loop, underlines, suggestion apply | `app/grammar.rs` |
| 8123–8330 | reorder, remap after remove | `app/selection.rs` |
| 8335–9090 | library paths, window state, legacy migration, iCloud mirrors | `app/storage.rs` |
| 9093–9610 | partition, dedupe, conflicts, merge store content | `app/conflicts.rs` |
| 9610–9908 | gdrive worker tick/events, push build | `app/sync.rs` |
| 9909–10031 | `set_ui_scale`, theme refresh, update checks | `app/prefs.rs` |
| 10032–11076 | save/load library, merge store, sort by uuid | `app/saveload.rs` |
| 11077–11365 | list Enter/Tab, inferred titles, url at char | `app/editing.rs` |
| 11906–12045 | sheet preview/match, screenshot, measure helpers | `app/preview_card.rs` |
| 12046–12836 | `apply_markup`, `edit_sheet_body` | `app/editing.rs` |
| 12837–13130 | created dates, snapshot history, autosnapshot | `app/history.rs` |
| 14599–15184 | attachments, image resolve, drops, import | `app/images.rs` / `app/import.rs` |
| 15185–15467 | dialogs, clipboard image, insert at cursor | `app/import.rs` |
| 18694–19125 | export worker apps, present export, file write | `export/worker.rs` |
| 19126–19880 | legacy PDF renderer, craft docx builders | `export/pdf.rs` / `export/docx.rs` |
| 20351–21083 | project archive, attachment cleanup, export writing | `app/archive.rs` |
| 21084–21493 | preview window, cache keys, pagination | `app/preview_render.rs` |
| 21494–21714 | slide image worker queue | `app/present_images.rs` |
| 21715–22477 | rendered preview items | `app/preview_render.rs` |
| 22478–23016 | style editor, sidebar swipe, palette commands | `app/menus.rs` |
| 23017–23759 | find/replace, find bar | `app/find.rs` |
| 23760–23968 | search popup | `app/search.rs` |
| 23969–24211 | internal links, backlinks, outline, offset jump | `app/links.rs` |
| 24212–24522 | history sidebar | `app/history.rs` |
| 24523–24851 | theme editor | `app/theme_editor.rs` |
| 24852–26066 | settings popup, conflicts, modal helpers | `app/settings.rs` |
| 26067–26935 | export style row, format cards, export popover | `app/export_ui.rs` |
| 26936–27171 | preview viewport | `app/export_ui.rs` |
| 27172–30550 | presentation | `present/*` |
| 30551–32180 | dashboard sidebar + overview | `app/dashboard.rs` |
| 32180–32540 | keyword manager | `app/keywords.rs` |
| 32541–34818 | `eframe::App` | `app/frame.rs` |

## Order of work

Each step ends in a green `cargo fmt --check && cargo clippy --locked --all-targets && cargo test --locked` (the CI trio) plus the screenshot smoke
(`cargo run -- --screenshot /tmp/smoke.png`, byte size > 10,000).

0. **Baseline.** Confirm the three CI commands pass untouched. Note
   `cargo test` wall time so a regression is visible.
1. **Tests out.** `mod tests;` + `src/tests/mod.rs` (9,735 lines). Pure cut;
   `super::` still points at the crate root. Do this first: it removes 22 % of
   the file and makes every later step's diff smaller. Split into
   `tests/{library,sync,export,present,editor,ui}.rs` in a second commit.
2. **Struct ownership.** Either `pub(crate)` the `WritingApp` fields, or move
   the struct + `new` into `app/mod.rs`. Decide once, here.
3. **Pure leaves** in the table above — one commit per file, bottom-up:
   `ui/color`, `model/*`, `theme/*`, `state/*`, `editor/*`, `fonts`, then
   `export/{blocks,styles}`.
4. **Export pipeline**, in this order: `html`, `rtf`, `pdf`, `present_pdf`,
   `pptx`, `docx`, `epub`, `worker`. Do not start `pdf` until `theme/export`
   is out; it is the herd of types everything else pulls in.
5. **Presentation**: `mod`, `render`, `console`.
6. **Feature methods** in the `impl` block — roughly one commit per row of the
   table, cheapest first (`prefs`, `search`, `links`, `theme_editor`,
   `keywords`, `history`, `selection`, `grammar`, `stats`, `onboarding`, then
   the big ones `library`, `editing`, `storage`, `saveload`, `settings`,
   `dashboard`, `export_ui`, `preview_render`).
7. **Frame.** `frame.rs` gets the trait impl and frame skeleton; then pull the
   header, sidebars, editor pane and status bar out of `ui()` into `app/ui/`.
8. **Tidy.** `//!` module docs in the style of `icons.rs`/`gdrive.rs`, delete
   now-unused imports, re-run the screenshot suite (`scripts/screens.sh`), and
   record the final map in this file.

## Rules while moving

* Move, don't rewrite. If something looks wrong, note it and keep moving.
* Each new file starts with the block's existing doc comments, then its own
  `use` list, then the moved code. Keep `#[cfg]` attributes attached.
* Prefer `use crate::model::sheet::Sheet;` over glob imports, except in tests.
* One module per commit, message `split: <module> out of main.rs (<n> lines)`,
  and keep a running ledger at the bottom of this file.
* If a cluster fights the split (shared mutable state across two features),
  leave it in place and note it rather than inventing a trait.

## Open questions

* `ui()` at 2,200 lines is a second project; do we split it inside step 7 or
  leave it as one `frame.rs` for now?
* `present/console.rs` (~1,500) and `app/settings.rs` (~1,200) may each want
  their own directory later.
* The `craft_*` export builders are pure enough to become `export/docx/` and
  `export/pdf/` directories on a third pass, if they keep growing.

## Ledger

| Step | Module | Lines moved | Checks |
| --- | --- | --- | --- |
| 1a | `src/tests/mod.rs` | 9,733 | fmt, clippy, 315 tests, screenshot |
| 1b | `src/tests/{library,editor,export,styles,preview,present,sync,prefs,proofing,ui}.rs` — fixtures stay in `mod.rs` | 8,846 redistributed | fmt, clippy, 315 tests ×3 |
| 2a | `src/ui/color.rs` | 170 | fmt, clippy, 315 tests |
| 2b | `src/model/sheet.rs` | 292 | fmt, clippy, 315 tests |
| 2c | `src/theme/{mod,desktop}.rs` | 911 | fmt, clippy, 315 tests |
| 2d | `src/state/window.rs` | 64 | fmt, clippy, 315 tests |
| 2e | `src/state/workers.rs` | 310 | fmt, clippy, 315 tests |
| 2f | `src/editor/{blocks,math,tables}.rs` | 810 | fmt, clippy, 315 tests |
| 2g | `src/editor/layouter.rs` | 605 | fmt, clippy, 315 tests |
| 2h | `src/editor/content.rs` | 457 | fmt, clippy, 315 tests |
| 2i | `src/fonts.rs` | 413 | fmt, clippy, 315 tests |
| 2j | `src/export/styles.rs` | 374 | fmt, clippy, 315 tests |
| 2k | `src/model/{editor,library,templates}.rs` | 612 | fmt, clippy, 315 tests |
| 3a | `src/export/{html,rtf,markdown}.rs` | 707 | fmt, clippy, 315 tests |
| 3b | `src/export/{pdf,present_pdf}.rs` | 1,902 | fmt, clippy, 315 tests |
| 3c | `src/export/pptx.rs` | 901 | fmt, clippy, 315 tests |
| 3d | `src/export/docx.rs` | 661 | fmt, clippy, 315 tests |
| 3e | `src/export/worker.rs` | 441 | fmt, clippy, 315 tests |
| 3f | `src/theme/export.rs` | 875 | fmt, clippy, 315 tests |
| 4a | `src/present/{mod,render,console}.rs` | 3,509 | fmt, clippy, 315 tests |
| 5a | `src/app/{preview,export_ui,archive}.rs` | 1,850 | fmt, clippy, 315 tests |
| 5b | `src/app/{images,import}.rs` | 865 | fmt, clippy, 315 tests |
| 5c | `src/app/{storage,saveload}.rs` | 1,774 | fmt, clippy, 315 tests |
| 5d | `src/app/{library,selection}.rs` | 2,064 | fmt, clippy, 315 tests |
| 5e | `src/app/{conflicts,sync}.rs` | 769 | fmt, clippy, 315 tests |
| 5f | `src/app/{grammar,history}.rs` | 978 | fmt, clippy, 315 tests |
| 5g | `src/app/{editing,find}.rs` | 1,823 | fmt, clippy, 315 tests |
| 5h | `src/app/{stats,onboarding,menus,search,links,prefs}.rs` | 1,963 | fmt, clippy, 315 tests |
| 5i | `src/app/{settings,dashboard,keywords,theme_editor}.rs` + export popover | 3,857 | fmt, clippy, 315 tests |
| 5j | export job, table editor, editor chrome, present images | 1,490 | fmt, clippy, 315 tests |
| 6a | `src/util.rs`, small types to model/state/storage | 330 | fmt, clippy, 315 tests |
| 6b | `src/app/state.rs` (WritingApp + new + constants) | 1,290 | fmt, clippy, 315 tests |
| 6c | `src/app/frame.rs` (eframe::App) | 2,295 | fmt, clippy, 315 tests, screenshot |

## Done

`main.rs` went from 44,553 lines to 253, and the tree is now the one at the
top of this file: `app/` (features), `model/`, `theme/`, `state/`, `editor/`,
`export/`, `present/`, `ui/`, `util.rs`, `fonts.rs`, and `tests/`. Every step
was a verbatim move verified with `cargo fmt --check`,
`cargo clippy --locked --all-targets` and the 315-test suite; the binary was
smoke-tested with `--screenshot` at the start and at the end (identical
180,846-byte image).

The wiring then moved into `src/lib.rs` (module list, re-exports, `run()` and
the web/native startup), leaving `main.rs` as the arguments-free entry point
that applies the Windows GUI-subsystem attribute and calls `ariadne::run()`.
Unit tests now build against the library target.

## Follow-up tidying (done)

- `Span` -> `editor/content.rs`; `TableEditorState` -> `app/table_editor.rs`;
  `MergeReport` -> `app/conflicts.rs`; `ImageStore`/`ExportImage` -> `export/`;
  export job types -> `export/worker.rs`. `app/state.rs` is now just the
  struct, `new()` and constants.
- `present/console.rs` split: the style panel (sidebar, theme card,
  `presenter_style`) -> `present/style.rs`.
