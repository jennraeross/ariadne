//! The chrome themes: built-in palettes, the user's custom ones, and the
//! resolved colours every panel paints with.

use egui::Color32;
use serde::{Deserialize, Serialize};

pub(crate) mod desktop;

use desktop::desktop_theme;

/// App chrome color scheme. Dark is the original look; the rest are
/// popular editor palettes expressed through the same roles, so every
/// surface re-skins through the table in [`AppTheme::palette`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub(crate) enum AppTheme {
    #[default]
    Dark,
    /// Follow the desktop: the Omarchy palette, read at startup (native only).
    Desktop,
    Light,
    Gruvbox,
    GruvboxLight,
    Dracula,
    Nord,
    NordLight,
    Catppuccin,
    CatppuccinLatte,
    RosePine,
    RosePineDawn,
    Everforest,
    EverforestLight,
    Solarized,
    SolarizedDark,
    TokyoNight,
    TokyoNightDay,
}

/// One color per chrome/editor role. Adding a theme means adding one
/// [`AppTheme::palette`] table; every accessor below reads one field.
#[derive(Clone, Copy)]
pub(crate) struct ThemePalette {
    pub(crate) bg_app: Color32,
    pub(crate) bg_panel: Color32,
    pub(crate) text_main: Color32,
    pub(crate) text_bright: Color32,
    pub(crate) text_dim: Color32,
    pub(crate) accent: Color32,
    pub(crate) ed_text: Color32,
    pub(crate) ed_marker: Color32,
    pub(crate) ed_heading: Color32,
    pub(crate) ed_code: Color32,
    pub(crate) ed_code_bg: Color32,
    pub(crate) ed_code_underline: Color32,
    pub(crate) ed_quote: Color32,
    pub(crate) ed_link_url: Color32,
    pub(crate) ed_dim2: Color32,
    pub(crate) ed_strike: Color32,
    pub(crate) ed_italic: Color32,
    pub(crate) ed_caret: Color32,
    pub(crate) grammar_spelling: Color32,
    pub(crate) ed_margin_mark: Color32,
    pub(crate) text_faint: Color32,
    pub(crate) card_selected: Color32,
    pub(crate) card_hover: Color32,
    pub(crate) bg_sheets: Color32,
    pub(crate) bg_sheets_header: Color32,
    /// Library sidebar column. Sits between the headerbar (`bg_panel`)
    /// and the sheets panel (`bg_sheets`), distinct from both.
    pub(crate) bg_sidebar: Color32,
}

impl AppTheme {
    pub(crate) fn title(self) -> &'static str {
        match self {
            AppTheme::Desktop => "Follow desktop",
            AppTheme::Dark => "Dark",
            AppTheme::Light => "Light",
            AppTheme::Gruvbox => "Gruvbox",
            AppTheme::GruvboxLight => "Gruvbox Light",
            AppTheme::Dracula => "Dracula",
            AppTheme::Nord => "Nord",
            AppTheme::NordLight => "Nord Light",
            AppTheme::Catppuccin => "Catppuccin Mocha",
            AppTheme::CatppuccinLatte => "Catppuccin Latte",
            AppTheme::RosePine => "Rosé Pine",
            AppTheme::RosePineDawn => "Rosé Pine Dawn",
            AppTheme::Everforest => "Everforest",
            AppTheme::EverforestLight => "Everforest Light",
            AppTheme::Solarized => "Solarized Light",
            AppTheme::SolarizedDark => "Solarized Dark",
            AppTheme::TokyoNight => "Tokyo Night",
            AppTheme::TokyoNightDay => "Tokyo Night Day",
        }
    }

    /// Every selectable theme, in menu order.
    pub(crate) fn all() -> [AppTheme; 18] {
        use AppTheme::*;
        [
            Desktop,
            Dark,
            Light,
            Gruvbox,
            GruvboxLight,
            Dracula,
            Nord,
            NordLight,
            Catppuccin,
            CatppuccinLatte,
            RosePine,
            RosePineDawn,
            Everforest,
            EverforestLight,
            Solarized,
            SolarizedDark,
            TokyoNight,
            TokyoNightDay,
        ]
    }

    /// Dark-section themes, in menu order.
    pub(crate) fn dark_themes() -> [AppTheme; 9] {
        use AppTheme::*;
        [
            Dark,
            Gruvbox,
            Dracula,
            Nord,
            Catppuccin,
            RosePine,
            Everforest,
            SolarizedDark,
            TokyoNight,
        ]
    }

    /// Light-section themes, in menu order.
    pub(crate) fn light_themes() -> [AppTheme; 8] {
        use AppTheme::*;
        [
            Light,
            GruvboxLight,
            NordLight,
            CatppuccinLatte,
            RosePineDawn,
            EverforestLight,
            Solarized,
            TokyoNightDay,
        ]
    }

    /// Whether the chrome base is the dark `egui::Visuals`.
    pub(crate) fn is_dark(self) -> bool {
        if self == AppTheme::Desktop {
            return desktop_theme().map(|(_, dark)| dark).unwrap_or(true);
        }
        !matches!(
            self,
            AppTheme::Light
                | AppTheme::GruvboxLight
                | AppTheme::NordLight
                | AppTheme::CatppuccinLatte
                | AppTheme::RosePineDawn
                | AppTheme::EverforestLight
                | AppTheme::Solarized
                | AppTheme::TokyoNightDay
        )
    }

    /// Full color table for this theme.
    pub(crate) fn palette(self) -> ThemePalette {
        if self == AppTheme::Desktop {
            return desktop_theme()
                .map(|(palette, _)| palette)
                .unwrap_or_else(|| AppTheme::Dark.palette());
        }
        match self {
            AppTheme::Desktop => unreachable!("handled above"),
            AppTheme::Dark => ThemePalette {
                bg_app: Color32::from_rgb(40, 40, 40),
                bg_panel: Color32::from_rgb(48, 48, 49),
                text_main: Color32::from_rgb(205, 205, 208),
                text_bright: Color32::WHITE,
                text_dim: Color32::from_rgb(130, 135, 145),
                accent: Color32::from_rgb(110, 190, 235),
                ed_text: Color32::from_rgb(210, 210, 212),
                ed_marker: Color32::from_rgb(110, 115, 125),
                ed_heading: Color32::from_rgb(95, 185, 250),
                ed_code: Color32::from_rgb(155, 220, 165),
                ed_code_bg: Color32::from_rgb(52, 52, 54),
                ed_code_underline: Color32::from_rgb(88, 94, 108),
                ed_quote: Color32::from_rgb(150, 160, 175),
                ed_link_url: Color32::from_rgb(125, 165, 200),
                ed_dim2: Color32::from_rgb(118, 123, 134),
                ed_strike: Color32::from_rgb(175, 175, 180),
                ed_italic: Color32::from_rgb(255, 220, 170),
                ed_caret: Color32::from_rgb(200, 225, 255),
                grammar_spelling: Color32::from_rgb(224, 108, 117),
                ed_margin_mark: Color32::from_rgb(115, 121, 132),
                text_faint: Color32::from_rgb(160, 160, 160),
                card_selected: Color32::from_rgb(58, 58, 59),
                card_hover: Color32::from_rgb(46, 46, 47),
                bg_sheets: Color32::from_rgb(32, 32, 33),
                bg_sheets_header: Color32::from_rgb(38, 38, 39),
                bg_sidebar: Color32::from_rgb(40, 40, 41),
            },
            AppTheme::Light => ThemePalette {
                bg_app: Color32::from_rgb(249, 247, 241),
                bg_panel: Color32::from_rgb(245, 242, 235),
                text_main: Color32::from_rgb(48, 47, 44),
                text_bright: Color32::from_rgb(24, 24, 22),
                text_dim: Color32::from_rgb(119, 115, 106),
                accent: Color32::from_rgb(43, 103, 214),
                ed_text: Color32::from_rgb(48, 47, 44),
                ed_marker: Color32::from_rgb(166, 161, 150),
                ed_heading: Color32::from_rgb(43, 103, 214),
                ed_code: Color32::from_rgb(45, 110, 70),
                ed_code_bg: Color32::from_rgb(240, 237, 230),
                ed_code_underline: Color32::from_rgb(206, 200, 190),
                ed_quote: Color32::from_rgb(127, 121, 110),
                ed_link_url: Color32::from_rgb(100, 130, 170),
                ed_dim2: Color32::from_rgb(150, 145, 135),
                ed_strike: Color32::from_rgb(150, 145, 135),
                ed_italic: Color32::from_rgb(160, 95, 30),
                ed_caret: Color32::from_rgb(43, 103, 214),
                grammar_spelling: Color32::from_rgb(190, 70, 80),
                ed_margin_mark: Color32::from_rgb(155, 150, 140),
                text_faint: Color32::from_rgb(128, 123, 114),
                card_selected: Color32::WHITE,
                card_hover: Color32::from_rgb(252, 249, 243),
                bg_sheets: Color32::from_rgb(248, 246, 240),
                bg_sheets_header: Color32::from_rgb(250, 248, 243),
                bg_sidebar: Color32::from_rgb(241, 237, 228),
            },
            AppTheme::Gruvbox => ThemePalette {
                bg_app: Color32::from_rgb(40, 40, 40),
                bg_panel: Color32::from_rgb(60, 56, 54),
                text_main: Color32::from_rgb(235, 219, 178),
                text_bright: Color32::from_rgb(251, 241, 199),
                text_dim: Color32::from_rgb(146, 131, 116),
                accent: Color32::from_rgb(131, 165, 152),
                ed_text: Color32::from_rgb(235, 219, 178),
                ed_marker: Color32::from_rgb(146, 131, 116),
                ed_heading: Color32::from_rgb(131, 165, 152),
                ed_code: Color32::from_rgb(184, 187, 38),
                ed_code_bg: Color32::from_rgb(60, 56, 54),
                ed_code_underline: Color32::from_rgb(102, 92, 84),
                ed_quote: Color32::from_rgb(146, 131, 116),
                ed_link_url: Color32::from_rgb(131, 165, 152),
                ed_dim2: Color32::from_rgb(168, 153, 132),
                ed_strike: Color32::from_rgb(146, 131, 116),
                ed_italic: Color32::from_rgb(254, 128, 25),
                ed_caret: Color32::from_rgb(250, 189, 47),
                grammar_spelling: Color32::from_rgb(251, 73, 52),
                ed_margin_mark: Color32::from_rgb(102, 92, 84),
                text_faint: Color32::from_rgb(168, 153, 132),
                card_selected: Color32::from_rgb(80, 73, 69),
                card_hover: Color32::from_rgb(60, 56, 54),
                bg_sheets: Color32::from_rgb(29, 32, 33),
                bg_sheets_header: Color32::from_rgb(40, 40, 40),
                bg_sidebar: Color32::from_rgb(44, 44, 43),
            },
            AppTheme::GruvboxLight => ThemePalette {
                bg_app: Color32::from_rgb(251, 241, 199),
                bg_panel: Color32::from_rgb(235, 219, 178),
                text_main: Color32::from_rgb(60, 56, 54),
                text_bright: Color32::from_rgb(40, 40, 40),
                text_dim: Color32::from_rgb(146, 131, 116),
                accent: Color32::from_rgb(69, 133, 136),
                ed_text: Color32::from_rgb(60, 56, 54),
                ed_marker: Color32::from_rgb(146, 131, 116),
                ed_heading: Color32::from_rgb(7, 102, 120),
                ed_code: Color32::from_rgb(121, 116, 14),
                ed_code_bg: Color32::from_rgb(235, 219, 178),
                ed_code_underline: Color32::from_rgb(146, 131, 116),
                ed_quote: Color32::from_rgb(124, 111, 100),
                ed_link_url: Color32::from_rgb(143, 63, 113),
                ed_dim2: Color32::from_rgb(146, 131, 116),
                ed_strike: Color32::from_rgb(124, 111, 100),
                ed_italic: Color32::from_rgb(175, 58, 3),
                ed_caret: Color32::from_rgb(69, 133, 136),
                grammar_spelling: Color32::from_rgb(157, 0, 6),
                ed_margin_mark: Color32::from_rgb(189, 174, 147),
                text_faint: Color32::from_rgb(124, 111, 100),
                card_selected: Color32::WHITE,
                card_hover: Color32::from_rgb(245, 233, 207),
                bg_sheets: Color32::from_rgb(238, 224, 200),
                bg_sheets_header: Color32::from_rgb(235, 219, 178),
                bg_sidebar: Color32::from_rgb(222, 205, 164),
            },
            AppTheme::Dracula => ThemePalette {
                bg_app: Color32::from_rgb(40, 42, 54),
                bg_panel: Color32::from_rgb(68, 71, 90),
                text_main: Color32::from_rgb(248, 248, 242),
                text_bright: Color32::WHITE,
                text_dim: Color32::from_rgb(98, 114, 164),
                accent: Color32::from_rgb(189, 147, 249),
                ed_text: Color32::from_rgb(248, 248, 242),
                ed_marker: Color32::from_rgb(98, 114, 164),
                ed_heading: Color32::from_rgb(139, 233, 253),
                ed_code: Color32::from_rgb(80, 250, 123),
                ed_code_bg: Color32::from_rgb(68, 71, 90),
                ed_code_underline: Color32::from_rgb(98, 114, 164),
                ed_quote: Color32::from_rgb(98, 114, 164),
                ed_link_url: Color32::from_rgb(255, 184, 108),
                ed_dim2: Color32::from_rgb(98, 114, 164),
                ed_strike: Color32::from_rgb(98, 114, 164),
                ed_italic: Color32::from_rgb(241, 250, 140),
                ed_caret: Color32::from_rgb(248, 248, 242),
                grammar_spelling: Color32::from_rgb(255, 85, 85),
                ed_margin_mark: Color32::from_rgb(98, 114, 164),
                text_faint: Color32::from_rgb(143, 147, 168),
                card_selected: Color32::from_rgb(68, 71, 90),
                card_hover: Color32::from_rgb(52, 55, 70),
                bg_sheets: Color32::from_rgb(30, 31, 41),
                bg_sheets_header: Color32::from_rgb(40, 42, 54),
                bg_sidebar: Color32::from_rgb(38, 40, 52),
            },
            AppTheme::Nord => ThemePalette {
                bg_app: Color32::from_rgb(46, 52, 64),
                bg_panel: Color32::from_rgb(59, 66, 82),
                text_main: Color32::from_rgb(229, 233, 240),
                text_bright: Color32::from_rgb(236, 239, 244),
                text_dim: Color32::from_rgb(139, 152, 184),
                accent: Color32::from_rgb(136, 192, 208),
                ed_text: Color32::from_rgb(229, 233, 240),
                ed_marker: Color32::from_rgb(76, 86, 106),
                ed_heading: Color32::from_rgb(136, 192, 208),
                ed_code: Color32::from_rgb(163, 190, 140),
                ed_code_bg: Color32::from_rgb(59, 66, 82),
                ed_code_underline: Color32::from_rgb(76, 86, 106),
                ed_quote: Color32::from_rgb(139, 152, 184),
                ed_link_url: Color32::from_rgb(143, 188, 187),
                ed_dim2: Color32::from_rgb(76, 86, 106),
                ed_strike: Color32::from_rgb(97, 110, 136),
                ed_italic: Color32::from_rgb(235, 203, 139),
                ed_caret: Color32::from_rgb(136, 192, 208),
                grammar_spelling: Color32::from_rgb(191, 97, 106),
                ed_margin_mark: Color32::from_rgb(76, 86, 106),
                text_faint: Color32::from_rgb(139, 152, 184),
                card_selected: Color32::from_rgb(67, 76, 94),
                card_hover: Color32::from_rgb(59, 66, 82),
                bg_sheets: Color32::from_rgb(36, 41, 51),
                bg_sheets_header: Color32::from_rgb(46, 52, 64),
                bg_sidebar: Color32::from_rgb(47, 53, 66),
            },
            AppTheme::NordLight => ThemePalette {
                // Unofficial: Nord ships no light variant. Snow Storm
                // surfaces with darkened Frost/Aurora accents so text
                // stays readable on the bright background.
                bg_app: Color32::from_rgb(236, 239, 244),
                bg_panel: Color32::from_rgb(229, 233, 240),
                text_main: Color32::from_rgb(59, 66, 82),
                text_bright: Color32::from_rgb(46, 52, 64),
                text_dim: Color32::from_rgb(76, 86, 106),
                accent: Color32::from_rgb(94, 129, 172),
                ed_text: Color32::from_rgb(59, 66, 82),
                ed_marker: Color32::from_rgb(76, 86, 106),
                ed_heading: Color32::from_rgb(94, 129, 172),
                ed_code: Color32::from_rgb(94, 140, 78),
                ed_code_bg: Color32::from_rgb(229, 233, 240),
                ed_code_underline: Color32::from_rgb(216, 222, 233),
                ed_quote: Color32::from_rgb(76, 86, 106),
                ed_link_url: Color32::from_rgb(63, 138, 150),
                ed_dim2: Color32::from_rgb(123, 136, 161),
                ed_strike: Color32::from_rgb(123, 136, 161),
                ed_italic: Color32::from_rgb(168, 123, 0),
                ed_caret: Color32::from_rgb(94, 129, 172),
                grammar_spelling: Color32::from_rgb(191, 97, 106),
                ed_margin_mark: Color32::from_rgb(216, 222, 233),
                text_faint: Color32::from_rgb(76, 86, 106),
                card_selected: Color32::WHITE,
                card_hover: Color32::from_rgb(229, 233, 240),
                bg_sheets: Color32::from_rgb(223, 228, 236),
                bg_sheets_header: Color32::from_rgb(229, 233, 240),
                bg_sidebar: Color32::from_rgb(210, 214, 224),
            },
            AppTheme::Catppuccin => ThemePalette {
                bg_app: Color32::from_rgb(30, 30, 46),
                bg_panel: Color32::from_rgb(49, 50, 68),
                text_main: Color32::from_rgb(205, 214, 244),
                text_bright: Color32::WHITE,
                text_dim: Color32::from_rgb(147, 153, 178),
                accent: Color32::from_rgb(203, 166, 247),
                ed_text: Color32::from_rgb(205, 214, 244),
                ed_marker: Color32::from_rgb(108, 112, 134),
                ed_heading: Color32::from_rgb(137, 180, 250),
                ed_code: Color32::from_rgb(166, 227, 161),
                ed_code_bg: Color32::from_rgb(49, 50, 68),
                ed_code_underline: Color32::from_rgb(88, 91, 112),
                ed_quote: Color32::from_rgb(147, 153, 178),
                ed_link_url: Color32::from_rgb(148, 226, 213),
                ed_dim2: Color32::from_rgb(108, 112, 134),
                ed_strike: Color32::from_rgb(147, 153, 178),
                ed_italic: Color32::from_rgb(250, 179, 135),
                ed_caret: Color32::from_rgb(245, 224, 220),
                grammar_spelling: Color32::from_rgb(243, 139, 168),
                ed_margin_mark: Color32::from_rgb(88, 91, 112),
                text_faint: Color32::from_rgb(166, 173, 200),
                card_selected: Color32::from_rgb(69, 71, 90),
                card_hover: Color32::from_rgb(49, 50, 68),
                bg_sheets: Color32::from_rgb(17, 17, 27),
                bg_sheets_header: Color32::from_rgb(24, 24, 37),
                bg_sidebar: Color32::from_rgb(33, 33, 47),
            },
            AppTheme::CatppuccinLatte => ThemePalette {
                bg_app: Color32::from_rgb(239, 241, 245),
                bg_panel: Color32::from_rgb(230, 233, 239),
                text_main: Color32::from_rgb(76, 79, 105),
                text_bright: Color32::from_rgb(17, 17, 27),
                text_dim: Color32::from_rgb(156, 160, 176),
                accent: Color32::from_rgb(136, 57, 239),
                ed_text: Color32::from_rgb(76, 79, 105),
                ed_marker: Color32::from_rgb(156, 160, 176),
                ed_heading: Color32::from_rgb(30, 102, 245),
                ed_code: Color32::from_rgb(64, 160, 43),
                ed_code_bg: Color32::from_rgb(230, 233, 239),
                ed_code_underline: Color32::from_rgb(172, 176, 190),
                ed_quote: Color32::from_rgb(124, 127, 147),
                ed_link_url: Color32::from_rgb(23, 146, 153),
                ed_dim2: Color32::from_rgb(156, 160, 176),
                ed_strike: Color32::from_rgb(124, 127, 147),
                ed_italic: Color32::from_rgb(254, 100, 11),
                ed_caret: Color32::from_rgb(136, 57, 239),
                grammar_spelling: Color32::from_rgb(210, 15, 57),
                ed_margin_mark: Color32::from_rgb(172, 176, 190),
                text_faint: Color32::from_rgb(108, 111, 133),
                card_selected: Color32::WHITE,
                card_hover: Color32::from_rgb(237, 239, 244),
                bg_sheets: Color32::from_rgb(228, 230, 237),
                bg_sheets_header: Color32::from_rgb(230, 233, 239),
                bg_sidebar: Color32::from_rgb(214, 217, 224),
            },
            AppTheme::RosePine => ThemePalette {
                bg_app: Color32::from_rgb(25, 23, 36),
                bg_panel: Color32::from_rgb(31, 29, 46),
                text_main: Color32::from_rgb(224, 222, 244),
                text_bright: Color32::WHITE,
                text_dim: Color32::from_rgb(144, 140, 170),
                accent: Color32::from_rgb(196, 167, 231),
                ed_text: Color32::from_rgb(224, 222, 244),
                ed_marker: Color32::from_rgb(110, 106, 134),
                ed_heading: Color32::from_rgb(196, 167, 231),
                ed_code: Color32::from_rgb(156, 207, 216),
                ed_code_bg: Color32::from_rgb(38, 35, 58),
                ed_code_underline: Color32::from_rgb(110, 106, 134),
                ed_quote: Color32::from_rgb(144, 140, 170),
                ed_link_url: Color32::from_rgb(246, 193, 119),
                ed_dim2: Color32::from_rgb(110, 106, 134),
                ed_strike: Color32::from_rgb(144, 140, 170),
                ed_italic: Color32::from_rgb(246, 193, 119),
                ed_caret: Color32::from_rgb(224, 222, 244),
                grammar_spelling: Color32::from_rgb(235, 111, 146),
                ed_margin_mark: Color32::from_rgb(82, 79, 103),
                text_faint: Color32::from_rgb(165, 161, 194),
                card_selected: Color32::from_rgb(38, 35, 58),
                card_hover: Color32::from_rgb(31, 29, 46),
                bg_sheets: Color32::from_rgb(20, 19, 31),
                bg_sheets_header: Color32::from_rgb(25, 23, 36),
                bg_sidebar: Color32::from_rgb(13, 12, 23),
            },
            AppTheme::RosePineDawn => ThemePalette {
                bg_app: Color32::from_rgb(250, 244, 237),
                bg_panel: Color32::from_rgb(242, 233, 225),
                text_main: Color32::from_rgb(87, 82, 121),
                text_bright: Color32::from_rgb(38, 35, 58),
                text_dim: Color32::from_rgb(152, 147, 165),
                accent: Color32::from_rgb(144, 122, 169),
                ed_text: Color32::from_rgb(87, 82, 121),
                ed_marker: Color32::from_rgb(152, 147, 165),
                ed_heading: Color32::from_rgb(40, 105, 131),
                ed_code: Color32::from_rgb(86, 148, 159),
                ed_code_bg: Color32::from_rgb(242, 233, 225),
                ed_code_underline: Color32::from_rgb(206, 202, 205),
                ed_quote: Color32::from_rgb(121, 117, 147),
                ed_link_url: Color32::from_rgb(234, 157, 52),
                ed_dim2: Color32::from_rgb(152, 147, 165),
                ed_strike: Color32::from_rgb(121, 117, 147),
                ed_italic: Color32::from_rgb(234, 157, 52),
                ed_caret: Color32::from_rgb(144, 122, 169),
                grammar_spelling: Color32::from_rgb(180, 99, 122),
                ed_margin_mark: Color32::from_rgb(206, 202, 205),
                text_faint: Color32::from_rgb(110, 106, 134),
                card_selected: Color32::WHITE,
                card_hover: Color32::from_rgb(247, 239, 230),
                bg_sheets: Color32::from_rgb(240, 231, 220),
                bg_sheets_header: Color32::from_rgb(242, 233, 225),
                bg_sidebar: Color32::from_rgb(226, 216, 206),
            },
            AppTheme::Everforest => ThemePalette {
                bg_app: Color32::from_rgb(45, 53, 59),
                bg_panel: Color32::from_rgb(52, 63, 68),
                text_main: Color32::from_rgb(211, 198, 170),
                text_bright: Color32::from_rgb(245, 240, 221),
                text_dim: Color32::from_rgb(147, 154, 141),
                accent: Color32::from_rgb(167, 192, 128),
                ed_text: Color32::from_rgb(211, 198, 170),
                ed_marker: Color32::from_rgb(127, 137, 125),
                ed_heading: Color32::from_rgb(127, 187, 179),
                ed_code: Color32::from_rgb(167, 192, 128),
                ed_code_bg: Color32::from_rgb(52, 63, 68),
                ed_code_underline: Color32::from_rgb(74, 85, 91),
                ed_quote: Color32::from_rgb(147, 154, 141),
                ed_link_url: Color32::from_rgb(127, 187, 179),
                ed_dim2: Color32::from_rgb(127, 137, 125),
                ed_strike: Color32::from_rgb(157, 169, 160),
                ed_italic: Color32::from_rgb(219, 188, 127),
                ed_caret: Color32::from_rgb(211, 198, 170),
                grammar_spelling: Color32::from_rgb(230, 126, 128),
                ed_margin_mark: Color32::from_rgb(74, 85, 91),
                text_faint: Color32::from_rgb(184, 196, 184),
                card_selected: Color32::from_rgb(61, 72, 77),
                card_hover: Color32::from_rgb(52, 63, 68),
                bg_sheets: Color32::from_rgb(35, 43, 48),
                bg_sheets_header: Color32::from_rgb(45, 53, 59),
                bg_sidebar: Color32::from_rgb(43, 53, 58),
            },
            AppTheme::EverforestLight => ThemePalette {
                bg_app: Color32::from_rgb(253, 246, 227),
                bg_panel: Color32::from_rgb(240, 234, 211),
                text_main: Color32::from_rgb(92, 106, 114),
                text_bright: Color32::from_rgb(30, 35, 38),
                text_dim: Color32::from_rgb(147, 159, 145),
                accent: Color32::from_rgb(141, 161, 1),
                ed_text: Color32::from_rgb(92, 106, 114),
                ed_marker: Color32::from_rgb(147, 159, 145),
                ed_heading: Color32::from_rgb(58, 148, 197),
                ed_code: Color32::from_rgb(141, 161, 1),
                ed_code_bg: Color32::from_rgb(240, 234, 211),
                ed_code_underline: Color32::from_rgb(197, 201, 197),
                ed_quote: Color32::from_rgb(122, 132, 120),
                ed_link_url: Color32::from_rgb(53, 167, 124),
                ed_dim2: Color32::from_rgb(147, 159, 145),
                ed_strike: Color32::from_rgb(122, 132, 120),
                ed_italic: Color32::from_rgb(223, 115, 87),
                ed_caret: Color32::from_rgb(141, 161, 1),
                grammar_spelling: Color32::from_rgb(248, 85, 82),
                ed_margin_mark: Color32::from_rgb(197, 201, 197),
                text_faint: Color32::from_rgb(111, 126, 94),
                card_selected: Color32::WHITE,
                card_hover: Color32::from_rgb(249, 243, 230),
                bg_sheets: Color32::from_rgb(243, 238, 219),
                bg_sheets_header: Color32::from_rgb(240, 234, 211),
                bg_sidebar: Color32::from_rgb(226, 219, 196),
            },
            AppTheme::Solarized => ThemePalette {
                bg_app: Color32::from_rgb(253, 246, 227),
                bg_panel: Color32::from_rgb(238, 232, 213),
                text_main: Color32::from_rgb(88, 110, 117),
                text_bright: Color32::from_rgb(7, 54, 66),
                text_dim: Color32::from_rgb(147, 161, 161),
                accent: Color32::from_rgb(38, 139, 210),
                ed_text: Color32::from_rgb(88, 110, 117),
                ed_marker: Color32::from_rgb(147, 161, 161),
                ed_heading: Color32::from_rgb(38, 139, 210),
                ed_code: Color32::from_rgb(133, 153, 0),
                ed_code_bg: Color32::from_rgb(238, 232, 213),
                ed_code_underline: Color32::from_rgb(147, 161, 161),
                ed_quote: Color32::from_rgb(131, 148, 150),
                ed_link_url: Color32::from_rgb(42, 161, 152),
                ed_dim2: Color32::from_rgb(147, 161, 161),
                ed_strike: Color32::from_rgb(131, 148, 150),
                ed_italic: Color32::from_rgb(203, 75, 22),
                ed_caret: Color32::from_rgb(38, 139, 210),
                grammar_spelling: Color32::from_rgb(220, 50, 47),
                ed_margin_mark: Color32::from_rgb(147, 161, 161),
                text_faint: Color32::from_rgb(101, 123, 131),
                card_selected: Color32::WHITE,
                card_hover: Color32::from_rgb(247, 241, 222),
                bg_sheets: Color32::from_rgb(239, 232, 210),
                bg_sheets_header: Color32::from_rgb(238, 232, 213),
                bg_sidebar: Color32::from_rgb(224, 217, 198),
            },
            AppTheme::SolarizedDark => ThemePalette {
                bg_app: Color32::from_rgb(0, 43, 54),
                bg_panel: Color32::from_rgb(7, 54, 66),
                text_main: Color32::from_rgb(131, 148, 150),
                text_bright: Color32::from_rgb(253, 246, 227),
                text_dim: Color32::from_rgb(88, 110, 117),
                accent: Color32::from_rgb(38, 139, 210),
                ed_text: Color32::from_rgb(131, 148, 150),
                ed_marker: Color32::from_rgb(88, 110, 117),
                ed_heading: Color32::from_rgb(38, 139, 210),
                ed_code: Color32::from_rgb(133, 153, 0),
                ed_code_bg: Color32::from_rgb(7, 54, 66),
                ed_code_underline: Color32::from_rgb(88, 110, 117),
                ed_quote: Color32::from_rgb(88, 110, 117),
                ed_link_url: Color32::from_rgb(42, 161, 153),
                ed_dim2: Color32::from_rgb(88, 110, 117),
                ed_strike: Color32::from_rgb(88, 110, 117),
                ed_italic: Color32::from_rgb(203, 75, 22),
                ed_caret: Color32::from_rgb(38, 139, 210),
                grammar_spelling: Color32::from_rgb(220, 50, 47),
                ed_margin_mark: Color32::from_rgb(88, 110, 117),
                text_faint: Color32::from_rgb(147, 161, 161),
                card_selected: Color32::from_rgb(14, 75, 88),
                card_hover: Color32::from_rgb(10, 62, 74),
                bg_sheets: Color32::from_rgb(0, 33, 43),
                bg_sheets_header: Color32::from_rgb(0, 43, 54),
                bg_sidebar: Color32::from_rgb(3, 43, 54),
            },
            AppTheme::TokyoNight => ThemePalette {
                bg_app: Color32::from_rgb(26, 27, 38),
                bg_panel: Color32::from_rgb(36, 40, 59),
                text_main: Color32::from_rgb(192, 202, 245),
                text_bright: Color32::from_rgb(223, 227, 245),
                text_dim: Color32::from_rgb(125, 134, 179),
                accent: Color32::from_rgb(122, 162, 247),
                ed_text: Color32::from_rgb(192, 202, 245),
                ed_marker: Color32::from_rgb(86, 95, 137),
                ed_heading: Color32::from_rgb(122, 162, 247),
                ed_code: Color32::from_rgb(158, 206, 106),
                ed_code_bg: Color32::from_rgb(36, 40, 59),
                ed_code_underline: Color32::from_rgb(59, 66, 97),
                ed_quote: Color32::from_rgb(154, 165, 206),
                ed_link_url: Color32::from_rgb(125, 207, 255),
                ed_dim2: Color32::from_rgb(86, 95, 137),
                ed_strike: Color32::from_rgb(154, 165, 206),
                ed_italic: Color32::from_rgb(224, 175, 104),
                ed_caret: Color32::from_rgb(192, 202, 245),
                grammar_spelling: Color32::from_rgb(247, 118, 142),
                ed_margin_mark: Color32::from_rgb(59, 66, 97),
                text_faint: Color32::from_rgb(169, 177, 214),
                card_selected: Color32::from_rgb(47, 53, 77),
                card_hover: Color32::from_rgb(36, 40, 59),
                bg_sheets: Color32::from_rgb(22, 22, 30),
                bg_sheets_header: Color32::from_rgb(26, 27, 38),
                bg_sidebar: Color32::from_rgb(29, 31, 44),
            },
            AppTheme::TokyoNightDay => ThemePalette {
                bg_app: Color32::from_rgb(225, 226, 231),
                bg_panel: Color32::from_rgb(216, 218, 227),
                text_main: Color32::from_rgb(55, 96, 191),
                text_bright: Color32::from_rgb(26, 27, 38),
                text_dim: Color32::from_rgb(132, 140, 181),
                accent: Color32::from_rgb(46, 125, 233),
                ed_text: Color32::from_rgb(55, 96, 191),
                ed_marker: Color32::from_rgb(132, 140, 181),
                ed_heading: Color32::from_rgb(46, 125, 233),
                ed_code: Color32::from_rgb(88, 117, 57),
                ed_code_bg: Color32::from_rgb(216, 218, 227),
                ed_code_underline: Color32::from_rgb(180, 181, 185),
                ed_quote: Color32::from_rgb(94, 103, 152),
                ed_link_url: Color32::from_rgb(17, 140, 116),
                ed_dim2: Color32::from_rgb(132, 140, 181),
                ed_strike: Color32::from_rgb(94, 103, 152),
                ed_italic: Color32::from_rgb(177, 92, 0),
                ed_caret: Color32::from_rgb(46, 125, 233),
                grammar_spelling: Color32::from_rgb(245, 42, 101),
                ed_margin_mark: Color32::from_rgb(180, 181, 185),
                text_faint: Color32::from_rgb(97, 114, 176),
                card_selected: Color32::WHITE,
                card_hover: Color32::from_rgb(222, 224, 232),
                bg_sheets: Color32::from_rgb(214, 216, 225),
                bg_sheets_header: Color32::from_rgb(216, 218, 227),
                bg_sidebar: Color32::from_rgb(200, 202, 212),
            },
        }
    }

    /// Paint roles live on [`ResolvedTheme`]; [`ThemePalette`] holds the data.
    // (Built-in tables, polarity, and titles follow.)

    /// Built-in theme as an effectively active theme.
    pub(crate) fn resolved(self) -> ResolvedTheme {
        ResolvedTheme {
            palette: self.palette(),
            dark: self.is_dark(),
        }
    }

    /// Key colors expanded from a built-in theme, as the "start from" seeds
    /// for the builder.
    pub(crate) fn custom_keys(self) -> crate::custom_theme::CustomKeys {
        use crate::custom_theme::triple;
        let p = self.palette();
        crate::custom_theme::CustomKeys {
            background: triple(p.bg_app),
            panel: triple(p.bg_panel),
            sidebar: triple(p.bg_sidebar),
            sheets: triple(p.bg_sheets),
            text: triple(p.text_main),
            dim: triple(p.text_dim),
            accent: triple(p.accent),
            green: triple(p.ed_code),
            amber: triple(p.ed_italic),
            red: triple(p.grammar_spelling),
        }
    }
}

/// Effectively active chrome: either a built-in theme or a user-built
/// custom. Recomputed every frame from the setting plus customs, so the
/// dozens of paint call sites never branch on the source.
#[derive(Clone, Copy)]
pub(crate) struct ResolvedTheme {
    pub(crate) palette: ThemePalette,
    pub(crate) dark: bool,
}

impl ResolvedTheme {
    pub(crate) fn bg_app(self) -> Color32 {
        self.palette.bg_app
    }
    pub(crate) fn bg_panel(self) -> Color32 {
        self.palette.bg_panel
    }
    pub(crate) fn text_main(self) -> Color32 {
        self.palette.text_main
    }
    pub(crate) fn text_bright(self) -> Color32 {
        self.palette.text_bright
    }
    pub(crate) fn text_dim(self) -> Color32 {
        self.palette.text_dim
    }
    pub(crate) fn accent(self) -> Color32 {
        self.palette.accent
    }
    pub(crate) fn accent_soft(self) -> Color32 {
        let a = self.accent();
        Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), if self.dark { 40 } else { 32 })
    }
    pub(crate) fn visuals(self) -> egui::Visuals {
        let p = self.palette;
        let mut v = if self.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        v.window_fill = p.bg_app;
        v.panel_fill = p.bg_panel;
        v.faint_bg_color = p.card_hover;
        v.extreme_bg_color = p.bg_sheets;
        v.code_bg_color = p.ed_code_bg;
        v.override_text_color = Some(p.text_main);
        v.hyperlink_color = p.accent;
        v.selection.bg_fill = self.accent_soft();
        v.selection.stroke.color = p.accent;
        v
    }
    pub(crate) fn ed_text(self) -> Color32 {
        self.palette.ed_text
    }
    pub(crate) fn ed_marker(self) -> Color32 {
        self.palette.ed_marker
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn ed_heading(self) -> Color32 {
        self.palette.ed_heading
    }
    pub(crate) fn ed_code(self) -> Color32 {
        self.palette.ed_code
    }
    pub(crate) fn ed_code_bg(self) -> Color32 {
        self.palette.ed_code_bg
    }
    pub(crate) fn ed_code_underline(self) -> Color32 {
        self.palette.ed_code_underline
    }
    pub(crate) fn ed_quote(self) -> Color32 {
        self.palette.ed_quote
    }
    pub(crate) fn ed_link_url(self) -> Color32 {
        self.palette.ed_link_url
    }
    pub(crate) fn ed_dim2(self) -> Color32 {
        self.palette.ed_dim2
    }
    pub(crate) fn ed_bold(self) -> Color32 {
        self.palette.text_bright
    }
    pub(crate) fn ed_strike(self) -> Color32 {
        self.palette.ed_strike
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn ed_italic(self) -> Color32 {
        self.palette.ed_italic
    }
    pub(crate) fn ed_caret(self) -> Color32 {
        self.palette.ed_caret
    }
    pub(crate) fn grammar_spelling(self) -> Color32 {
        self.palette.grammar_spelling
    }
    pub(crate) fn grammar_issue(self) -> Color32 {
        self.accent()
    }
    pub(crate) fn ed_margin_mark(self) -> Color32 {
        self.palette.ed_margin_mark
    }
    pub(crate) fn text_faint(self) -> Color32 {
        self.palette.text_faint
    }
    pub(crate) fn card_selected(self) -> Color32 {
        self.palette.card_selected
    }
    pub(crate) fn card_hover(self) -> Color32 {
        self.palette.card_hover
    }
    pub(crate) fn bg_sheets(self) -> Color32 {
        self.palette.bg_sheets
    }
    pub(crate) fn bg_sheets_header(self) -> Color32 {
        self.palette.bg_sheets_header
    }
    pub(crate) fn bg_sidebar(self) -> Color32 {
        self.palette.bg_sidebar
    }
}

impl Default for ResolvedTheme {
    fn default() -> Self {
        Self {
            palette: AppTheme::Dark.palette(),
            dark: true,
        }
    }
}
pub(crate) mod export;
