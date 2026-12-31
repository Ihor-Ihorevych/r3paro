//! Native (system TrueType) fonts: what `Canvas.CreateNativeFont` returns and what the GUI uses for languages
//! HP3's bitmap fonts do not cover (`SAPFont.<language>` lists them). Glyphs are rasterized once into an atlas
//! texture made at run time.
//!
//! The fonts come from the user's system (Windows' Fonts folder, Android's /system/fonts, common Linux
//! paths); `HP3_FONT` names a font file to use instead. Sizes are scaled from 600 lines to the screen;
//! NOT yet matched to HP3's text sizes.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use hp3_assets::font::{Font, Glyph};
use hp3_assets::loader::Image;
use hp3_script::fx::FxHashMap as HashMap;
use hp3_script::{ObjId, Vm};

use crate::world;

/// Characters every native font carries: printable ASCII, Latin-1 and Latin Extended-A (Latvian), Cyrillic with
/// Ukrainian's Ґ, common punctuation, and Georgian when that is the language. Chinese (zhs) adds the characters its
/// texts use (`chinese_used`).
pub fn charset(language: &str) -> Vec<char> {
    let mut v: Vec<char> =
        (0x20u32..0x7f).chain(0xa0..0x180).chain(0x400..0x460).chain(0x490..0x492).filter_map(char::from_u32).collect();
    v.extend(['–', '—', '‘', '’', '“', '”', '„', '…', '«', '»', '№', '•', '™']);
    if language == "geo" {
        v.extend((0x10d0u32..0x1100).filter_map(char::from_u32));
    }
    v
}

/// The Chinese characters in the texts of a language (`<System>/*.<language>`): rasterizing only these keeps a font on
/// one page.
fn chinese_used(system: &Path, language: &str) -> Vec<char> {
    let mut used = std::collections::BTreeSet::new();
    for path in std::fs::read_dir(system).into_iter().flatten().flatten().map(|e| e.path()) {
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(language))
            && let Ok(data) = std::fs::read(&path)
        {
            used.extend(String::from_utf8_lossy(&data).chars().filter(|&c| crate::linebreak::is_wide(c)));
        }
    }
    used.into_iter().collect()
}

/// Fonts that fill in what the main one lacks (Georgian letters, Chinese characters), in the order they are tried.
fn fallback_files(language: &str, system: &Path) -> Vec<Vec<u8>> {
    if language == "zhs" {
        // The launcher puts the font next to the texts, the browser build in /fonts; the rest are the system's own. One is enough.
        let windows = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        let candidates = [
            system.join("NotoSansSC-Regular.ttf"),
            "/fonts/NotoSansSC-Regular.ttf".into(),
            format!("{windows}\\Fonts\\msyh.ttc").into(),
            format!("{windows}\\Fonts\\simhei.ttf").into(),
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc".into(),
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc".into(),
            "/system/fonts/NotoSansCJK-Regular.ttc".into(),
        ];
        return candidates.iter().find_map(|p: &PathBuf| std::fs::read(p).ok()).into_iter().collect();
    }
    if language != "geo" {
        return Vec::new();
    }
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let candidates = [
        "/system/fonts/NotoSansGeorgian-VF.ttf".to_string(),
        "/system/fonts/NotoSansGeorgian-Regular.ttf".into(),
        "/system/fonts/NotoSansGeorgian-Regular.otf".into(),
        format!("{windows}\\Fonts\\sylfaen.ttf"),
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into(),
    ];
    candidates.iter().filter_map(|p| std::fs::read(p).ok()).collect()
}

/// A font file for a family name.
fn font_file(family: &str) -> Option<Vec<u8>> {
    if let Ok(p) = std::env::var("HP3_FONT")
        && let Ok(d) = std::fs::read(p)
    {
        return Some(d);
    }
    let f = family.to_ascii_lowercase();
    let mut names: Vec<&str> = Vec::new();
    if f.contains("ms sans serif") || f.contains("microsoft sans") {
        names.push("micross.ttf");
    }
    if f.contains("arial") {
        names.push("arial.ttf");
    }
    names.extend(["tahoma.ttf", "arial.ttf", "segoeui.ttf"]);
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let dirs = [format!("{windows}\\Fonts"), "/system/fonts".into(), "/usr/share/fonts/truetype/dejavu".into()];
    for d in &dirs {
        for n in &names {
            if let Ok(data) = std::fs::read(std::path::Path::new(d).join(n)) {
                return Some(data);
            }
        }
    }
    // (the browser build: the page puts Noto Sans there, which covers Latin and Cyrillic)
    for p in ["/system/fonts/Roboto-Regular.ttf", "/system/fonts/DroidSans.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/fonts/NotoSans-Regular.ttf"] {
        if let Ok(data) = std::fs::read(p) {
            return Some(data);
        }
    }
    None
}

#[derive(Default)]
pub struct NativeFonts {
    /// Font objects made here: their glyphs (on one page) and the page's texture object.
    pub fonts: HashMap<ObjId, Rc<(Font, ObjId)>>,
    /// Images of textures made at run time, by texture object.
    pub images: HashMap<ObjId, Rc<Image>>,
    by_name: HashMap<(String, u32), Option<ObjId>>,
    /// The language's fallback fonts and the characters its texts add, read once for all sizes.
    extra: Option<Rc<(Vec<fontdue::Font>, Vec<char>)>>,
}

/// A font object for a system font family at `px` pixels (cached).
pub fn create(vm: &mut Vm<'_>, family: &str, px: u32) -> Option<ObjId> {
    let px = px.clamp(6, 96);
    let key = (family.to_ascii_lowercase(), px);
    if let Some(f) = world(vm).native_fonts.by_name.get(&key) {
        return *f;
    }
    let made = rasterize(vm, family, px);
    world(vm).native_fonts.by_name.insert(key, made);
    made
}

fn rasterize(vm: &mut Vm<'_>, family: &str, px: u32) -> Option<ObjId> {
    let data = font_file(family)?;
    let face = fontdue::Font::from_bytes(data, fontdue::FontSettings::default()).ok()?;
    let language = world(vm).config.language.clone();
    let chinese = language == "zhs";
    let extra = match world(vm).native_fonts.extra.clone() {
        Some(e) => e,
        None => {
            let system = world(vm).config.system.clone();
            let parse = |d| fontdue::Font::from_bytes(d, fontdue::FontSettings::default()).ok();
            let fonts = fallback_files(&language, &system).into_iter().filter_map(parse).collect();
            let e = Rc::new((fonts, if chinese { chinese_used(&system, &language) } else { Vec::new() }));
            world(vm).native_fonts.extra = Some(e.clone());
            e
        }
    };
    let (fallbacks, used) = (&extra.0, &extra.1);
    let size = px as f32;
    let line = face.horizontal_line_metrics(size)?;
    let height = (line.ascent - line.descent).ceil().max(1.0) as i32;
    // Each glyph gets a cell as wide as its advance and as tall as the line, the bitmap at its offsets.
    let page_width: i32 = if chinese { 2048 } else { 1024 };
    let mut chars = charset(&language);
    chars.extend(used);
    let mut cells = Vec::new();
    let (mut x, mut y) = (0i32, 0i32);
    for &c in &chars {
        // A letter the main font lacks comes from the first fallback that has it.
        // Chinese dashes and ellipses come from the Chinese font, which sets them on the middle of the line.
        let own_first = !(chinese && matches!(c, '—' | '…' | '·'));
        let main = std::iter::once(&face);
        let source = if own_first {
            main.chain(fallbacks).find(|f| f.lookup_glyph_index(c) != 0)
        } else {
            fallbacks.iter().chain(main).find(|f| f.lookup_glyph_index(c) != 0)
        };
        let source = source.unwrap_or(&face);
        let (m, bitmap) = source.rasterize(c, size);
        let advance = m.advance_width.round().max(1.0) as i32;
        if x + advance > page_width {
            x = 0;
            y += height + 1;
        }
        cells.push((c, x, y, advance, m, bitmap));
        x += advance + 1;
    }
    // A page of Chinese is big enough for the rounding up to matter.
    let atlas_h = if chinese { (y + height + 1 + 3) & !3 } else { ((y + height + 1) as u32).next_power_of_two() as i32 };
    let mut rgba = vec![0u8; (page_width * atlas_h * 4) as usize];
    let mut glyphs = Vec::new();
    let mut remap = Vec::new();
    for (c, cx, cy, advance, m, bitmap) in cells {
        let ox = cx + m.xmin;
        let oy = cy + (line.ascent.round() as i32) - (m.height as i32 + m.ymin);
        for by in 0..m.height {
            for bx in 0..m.width {
                let (px_, py_) = (ox + bx as i32, oy + by as i32);
                if px_ < 0 || py_ < 0 || px_ >= page_width || py_ >= atlas_h {
                    continue;
                }
                let i = ((py_ * page_width + px_) * 4) as usize;
                rgba[i..i + 4].copy_from_slice(&[255, 255, 255, bitmap[by * m.width + bx]]);
            }
        }
        remap.push((c as u32 as u16, glyphs.len() as u16));
        glyphs.push(Glyph { u: cx, v: cy, width: advance, height, texture: 0 });
    }
    let font = Font { glyphs, textures: Vec::new(), kerning: 0, remap, is_remapped: 1 };
    // Objects scripts and the renderer can refer to: the font and its page texture.
    let font_class = vm.db.native_class("Font")?;
    let tex_class = vm.db.find("Texture")?;
    let name = vm.db.names.intern(&format!("NativeFont_{family}_{px}"));
    let font_obj = vm.new_object(font_class, name);
    let page = vm.new_object(tex_class, name);
    let image = Image { width: page_width as u32, height: atlas_h as u32, rgba, masked: false, translucent: false };
    let nf = &mut world(vm).native_fonts;
    nf.images.insert(page, Rc::new(image));
    nf.fonts.insert(font_obj, Rc::new((font, page)));
    Some(font_obj)
}

/// A texture object made at run time from `image` (straight, not premultiplied, alpha): what a canvas tile
/// can draw like any other texture. Used for art drawn by the engine itself (the Quidditch HUD's SVGs).
pub fn register_image(vm: &mut Vm<'_>, name: &str, image: Image) -> Option<ObjId> {
    let tex_class = vm.db.find("Texture")?;
    let name = vm.db.names.intern(name);
    let tex = vm.new_object(tex_class, name);
    world(vm).native_fonts.images.insert(tex, Rc::new(image));
    Some(tex)
}

/// Whether the configured language draws its text with system fonts (its script is missing from HP3's
/// bitmap fonts).
pub fn need_sap_font(vm: &mut Vm<'_>) -> bool {
    // The language is kept in lower case. Ukrainian, Belarusian, Georgian, Latvian, German, French (fre), Spanish (est), Russian (rsl), Slovenian (slv), Simplified Chinese (zhs) and the two Portuguese (ptb, ptp) are Flipendo's translations.
    // The subtitles stay in the language of the voices, so Russian voices need them whatever the menus speak (English voices do
    // not: an install that has both draws English with HP3's own fonts).
    let russian_voices = vm.db.set.language == "rus";
    let w = world(vm);
    matches!(w.config.language.as_str(), "rus" | "cze" | "pol" | "tha" | "jap" | "kor" | "sim" | "tra" | "ukr" | "bel" | "geo" | "lav" | "ger" | "fre" | "est" | "rsl" | "ptb" | "ptp" | "slv" | "zhs") || russian_voices
}

/// The system font standing in for a bitmap font of the size class in `bitmap_name` (Tiny, Small, Med, Big,
/// Huge), from `SAPFont.<language>`.
pub fn sap_font_for(vm: &mut Vm<'_>, bitmap_name: &str, screen_h: f32) -> Option<ObjId> {
    let n = bitmap_name.to_ascii_lowercase();
    let class = if n.contains("tiny") {
        "Tiny"
    } else if n.contains("small") {
        "Small"
    } else if n.contains("med") {
        "Med"
    } else {
        "Big"
    };
    // Most languages name the sizes; Russian numbers them (1 big, 2 medium, 3 tiny, 4 small).
    let numbered = match class {
        "Big" => "Font1",
        "Med" => "Font2",
        "Tiny" => "Font3",
        _ => "Font4",
    };
    let cfg = &mut world(vm).config;
    let name = cfg.localize("SAPFont", "all", &format!("{class}FontName")).or_else(|| cfg.localize("SAPFont", "all", &format!("{numbered}Name")));
    let size = cfg.localize("SAPFont", "all", &format!("{class}FontSize")).or_else(|| cfg.localize("SAPFont", "all", &format!("{numbered}Size")));
    let family = name.unwrap_or_else(|| "Arial".into());
    let size: f32 = size.and_then(|s| s.trim().parse().ok()).unwrap_or(16.0);
    create(vm, &family, (size * screen_h / 600.0).round() as u32)
}
