//! Runtime font loading: no CJK font bytes embedded in the executable.
//!
//! Windows uses the OS Microsoft YaHei faces (`msyh.ttc` / `msyhbd.ttc`).
//! Linux/macOS try the usual system CJK collections. If none exist, egui's
//! built-in fonts remain, so the app still starts (non-CJK systems may show
//! tofu for Chinese, which is preferable to shipping 2+ MB per font weight).

use eframe::egui::{FontData, FontDefinitions, FontFamily, FontId};
use std::borrow::Cow;
use std::path::Path;
use std::sync::OnceLock;

pub const BOLD_FAMILY: &str = "RustCatchBold";

static FONT_REPORT: OnceLock<FontReport> = OnceLock::new();

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontReport {
    pub regular: Option<String>,
    pub bold: Option<String>,
}

fn candidates() -> &'static [(&'static str, u32)] {
    #[cfg(windows)]
    {
        &[
            (r"C:\Windows\Fonts\msyh.ttc", 0),
            (r"C:\Windows\Fonts\msyhbd.ttc", 0),
        ]
    }
    #[cfg(target_os = "macos")]
    {
        &[
            ("/System/Library/Fonts/PingFang.ttc", 0),
            ("/System/Library/Fonts/Hiragino Sans GB.ttc", 0),
        ]
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        &[
            ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 0),
            ("/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc", 0),
            ("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc", 0),
        ]
    }
}

fn load_face(fonts: &mut FontDefinitions, path: &str, index: u32, name: &str) -> bool {
    let Ok(bytes) = std::fs::read(Path::new(path)) else {
        return false;
    };
    if bytes.len() < 1024 {
        return false;
    }
    fonts.font_data.insert(
        name.to_owned(),
        FontData {
            font: Cow::Owned(bytes),
            index,
            tweak: Default::default(),
        },
    );
    true
}

/// Builds egui font definitions with the best available system CJK faces.
pub fn build_font_definitions() -> (FontDefinitions, FontReport) {
    let mut fonts = FontDefinitions::default();
    let mut report = FontReport {
        regular: None,
        bold: None,
    };
    let mut regular_name: Option<String> = None;
    let mut bold_name: Option<String> = None;

    for (path, index) in candidates() {
        let is_bold = path.to_ascii_lowercase().contains("bd")
            || path.to_ascii_lowercase().contains("bold");
        let name = if is_bold {
            BOLD_FAMILY.to_owned()
        } else {
            "RustCatchCJK".to_owned()
        };
        if fonts.font_data.contains_key(&name) {
            continue;
        }
        if load_face(&mut fonts, path, *index, &name) {
            if is_bold {
                report.bold = Some((*path).to_owned());
                bold_name = Some(name);
            } else {
                report.regular = Some((*path).to_owned());
                regular_name = Some(name);
            }
        }
    }

    if let Some(name) = regular_name {
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            let list = fonts.families.entry(family).or_default();
            list.insert(0, name.clone());
        }
    }
    if bold_name.is_some() {
        fonts.families.insert(
            FontFamily::Name(BOLD_FAMILY.into()),
            vec![BOLD_FAMILY.to_owned()],
        );
    }
    let _ = FONT_REPORT.set(report.clone());
    (fonts, report)
}

/// IDM-like headings use the real bold face when the OS provides one.
pub fn heading_font(size: f32) -> FontId {
    if FONT_REPORT
        .get()
        .and_then(|report| report.bold.as_ref())
        .is_some()
    {
        FontId::new(size, FontFamily::Name(BOLD_FAMILY.into()))
    } else {
        FontId::proportional(size)
    }
}

pub fn install_chinese_font(ctx: &eframe::egui::Context) {
    let (fonts, report) = build_font_definitions();
    eprintln!("font_report: regular={:?} bold={:?}", report.regular, report.bold);
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definitions_register_regular_and_named_bold_families() {
        let (fonts, report) = build_font_definitions();
        #[cfg(windows)]
        {
            assert!(report.regular.as_deref().map(|p| p.contains("msyh.ttc")).unwrap_or(false), "regular={:?}", report);
            assert!(report.bold.as_deref().map(|p| p.contains("msyhbd.ttc")).unwrap_or(false), "bold={:?}", report);
        }
        if report.regular.is_some() {
            assert!(
                fonts.families[&FontFamily::Proportional]
                    .first()
                    .map(String::as_str)
                    == Some("RustCatchCJK")
            );
        }
        if report.bold.is_some() {
            assert_eq!(
                fonts.families[&FontFamily::Name(BOLD_FAMILY.into())],
                vec![BOLD_FAMILY.to_owned()]
            );
            assert_eq!(heading_font(20.0).family, FontFamily::Name(BOLD_FAMILY.into()));
        }
    }

    #[test]
    #[cfg(windows)]
    fn system_yahei_faces_cover_cjk() {
        use ab_glyph::Font;
        for index in 0..2u32 {
            let bytes = std::fs::read(r"C://Windows//Fonts//msyh.ttc").expect("msyh.ttc");
            let font = ab_glyph::FontVec::try_from_vec_and_index(bytes, index).expect("parse face");
            eprintln!("face {} glyphid 中={} 口={}", index, font.glyph_id('中').0, font.glyph_id('口').0);
            assert_ne!(font.glyph_id('中').0, 0, "face {} should contain CJK", index);
        }
    }

    #[test]
    fn no_embedded_cjk_font_bytes() {
        // Guards against re-introducing a multi-megabyte embedded font macro.
        let source = include_str!("fonts.rs");
        assert!(!source.contains(concat!("include_bytes", "!")));
    }
}
