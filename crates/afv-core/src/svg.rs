//! SVG über resvg: Größe beim Öffnen, Rendern in beliebiger Pixelgröße (scharf bei jedem Zoom).

use crate::lang::t;
use crate::tr;
use std::path::Path;

use resvg::tiny_skia::{Color, Pixmap, Transform};
use resvg::usvg::{FontdbResolver, Options, Resolvers, Tree};

thread_local! {
    /// Systemschriften erst laden, wenn ein SVG Text enthält.
    static FONTS: FontdbResolver = FontdbResolver::system();
}

pub struct Svg {
    tree: Tree,
}

impl Svg {
    pub fn open(path: &Path) -> Result<Svg, String> {
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        Svg::from_data(&data, path.parent())
    }

    /// SVG aus dem Speicher; `dir` löst relative Verweise auf (Bilder).
    pub fn from_data(data: &[u8], dir: Option<&Path>) -> Result<Svg, String> {
        let opt = Options { resources_dir: dir.map(Path::to_path_buf), ..Options::default() };
        let tree = FONTS
            .with(|fonts| Tree::from_data(data, &opt, &Resolvers { font: fonts, ..Resolvers::default() }))
            .map_err(|e| tr!("SVG nicht lesbar: {e}", "SVG not readable: {e}"))?;
        Ok(Svg { tree })
    }

    /// Größe in Pixeln bei 96 dpi.
    pub fn size(&self) -> (f32, f32) {
        let s = self.tree.size();
        (s.width(), s.height())
    }

    /// BGRA (vormultipliziert) auf weißem Grund.
    pub fn render(&self, w: u32, h: u32) -> Result<Vec<u8>, String> {
        let mut pm = Pixmap::new(w.max(1), h.max(1)).ok_or(t("Zu groß", "Too large"))?;
        pm.fill(Color::WHITE);
        let (sw, sh) = self.size();
        resvg::render(&self.tree, Transform::from_scale(w as f32 / sw, h as f32 / sh), &mut pm.as_mut());
        let mut data = pm.take();
        for px in data.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        Ok(data)
    }
}
