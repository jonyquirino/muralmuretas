//! Ícones do tema do sistema: procura com `freedesktop-icons`, rasteriza
//! (SVG com resvg, PNG com tiny-skia) e guarda a textura em cache.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use eframe::egui::{self, ColorImage, TextureHandle, TextureId, TextureOptions, Vec2};
use freedesktop_icons::lookup;
use resvg::tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};
use resvg::usvg;

/// Ícones novos carregados por frame; o resto fica para os frames seguintes
/// (evita travar a primeira pintura com muitos itens).
const LOADS_PER_FRAME: usize = 6;

pub struct IconCache {
    theme: String,
    /// nome (ou caminho) -> (tamanho em pixels, textura). `None` = não achou.
    textures: HashMap<String, (u32, Option<TextureHandle>)>,
    loads_left: usize,
}

impl IconCache {
    pub fn new() -> Self {
        Self {
            theme: detect_theme(),
            textures: HashMap::new(),
            loads_left: LOADS_PER_FRAME,
        }
    }

    /// Chamar uma vez por frame.
    pub fn begin_frame(&mut self) {
        self.loads_left = LOADS_PER_FRAME;
    }

    /// Textura do ícone com `px` pixels no maior lado.
    /// `None` se não existe ou se só vai carregar num próximo frame.
    pub fn get(&mut self, ctx: &egui::Context, name: &str, px: u32) -> Option<(TextureId, Vec2)> {
        if let Some((cached_px, texture)) = self.textures.get(name)
            && *cached_px == px
        {
            return texture.as_ref().map(|t| (t.id(), t.size_vec2()));
        }
        if self.loads_left == 0 {
            ctx.request_repaint();
            return None;
        }
        self.loads_left -= 1;

        let texture = find_icon(&self.theme, name, px)
            .and_then(|path| load_image(&path, px))
            .map(|image| ctx.load_texture(format!("icone:{name}"), image, TextureOptions::LINEAR));
        let result = texture.as_ref().map(|t| (t.id(), t.size_vec2()));
        self.textures.insert(name.to_owned(), (px, texture));
        result
    }
}

/// Caminho absoluto é usado direto; nome é procurado no tema
/// (com fallback do próprio crate para hicolor e /usr/share/pixmaps).
fn find_icon(theme: &str, name: &str, px: u32) -> Option<PathBuf> {
    let path = Path::new(name);
    if path.is_absolute() {
        return path.is_file().then(|| path.to_owned());
    }
    // Alguns .desktop trazem "nome.png" em vez de só "nome".
    let name = match path.extension().and_then(|e| e.to_str()) {
        Some("png" | "svg" | "svgz" | "xpm") => path.file_stem()?.to_str()?,
        _ => name,
    };
    let size = u16::try_from(px).unwrap_or(u16::MAX);
    lookup(name).with_size(size).with_theme(theme).find()
}

fn load_image(path: &Path, px: u32) -> Option<ColorImage> {
    let data = std::fs::read(path).ok()?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let pixmap = match ext.as_str() {
        "svg" | "svgz" => render_svg(&data, px)?,
        "png" => shrink(Pixmap::decode_png(&data).ok()?, px)?,
        _ => return None, // XPM e outros: usa o ícone reserva
    };
    let size = [pixmap.width() as usize, pixmap.height() as usize];
    Some(ColorImage::from_rgba_premultiplied(size, pixmap.data()))
}

/// Rasteriza o SVG já no tamanho final (nítido em qualquer escala).
fn render_svg(data: &[u8], px: u32) -> Option<Pixmap> {
    let tree = usvg::Tree::from_data(data, &usvg::Options::default()).ok()?;
    let size = tree.size();
    let scale = px as f32 / size.width().max(size.height());
    let w = ((size.width() * scale).round() as u32).max(1);
    let h = ((size.height() * scale).round() as u32).max(1);
    let mut pixmap = Pixmap::new(w, h)?;
    resvg::render(&tree, Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Some(pixmap)
}

/// PNG bem maior que o necessário é reduzido com filtro bicúbico;
/// se o tamanho já é parecido, fica como está.
fn shrink(src: Pixmap, px: u32) -> Option<Pixmap> {
    let largest = src.width().max(src.height());
    if largest <= px + px / 4 {
        return Some(src);
    }
    let scale = px as f32 / largest as f32;
    let w = ((src.width() as f32 * scale).round() as u32).max(1);
    let h = ((src.height() as f32 * scale).round() as u32).max(1);
    let mut dst = Pixmap::new(w, h)?;
    let paint = PixmapPaint {
        quality: FilterQuality::Bicubic,
        ..PixmapPaint::default()
    };
    dst.draw_pixmap(0, 0, src.as_ref(), &paint, Transform::from_scale(scale, scale), None);
    Some(dst)
}

/// Tema de ícones do Cinnamon; cai para o do GNOME e depois para "hicolor".
fn detect_theme() -> String {
    ["org.cinnamon.desktop.interface", "org.gnome.desktop.interface"]
        .iter()
        .find_map(|schema| gsettings_icon_theme(schema))
        .unwrap_or_else(|| "hicolor".to_owned())
}

fn gsettings_icon_theme(schema: &str) -> Option<String> {
    let out = Command::new("gsettings")
        .args(["get", schema, "icon-theme"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let name = String::from_utf8(out.stdout).ok()?;
    let name = name.trim().trim_matches('\'');
    (!name.is_empty()).then(|| name.to_owned())
}
