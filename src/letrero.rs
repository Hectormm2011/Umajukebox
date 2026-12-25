//! El texto del panel de luces y las letras de Windows que usa la app.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use std::sync::{Arc, LazyLock};

/// Archivo e índice dentro de él. La primera que tenga la letra es la que se usa.
const LETRAS: [(&str, u32); 6] =
    [("segoeuib.ttf", 0), ("YuGothB.ttc", 0), ("malgunbd.ttf", 0), ("msyhbd.ttc", 0), ("seguisym.ttf", 0), ("seguiemj.ttf", 0)];

/// Ocupan unos 60 MB: se leen una vez y las comparten los menús y el panel de luces.
static LEIDAS: LazyLock<Vec<(&str, u32, Vec<u8>)>> = LazyLock::new(|| {
    let d = std::env::var("WINDIR").unwrap_or("C:\\Windows".into());
    LETRAS.into_iter().filter_map(|(n, i)| Some((n, i, std::fs::read(format!("{d}\\Fonts\\{n}")).ok()?))).collect()
});

pub fn letras_de_egui() -> egui::FontDefinitions {
    let mut f = egui::FontDefinitions::default();
    let mut nombres = vec![];
    for (n, i, b) in LEIDAS.iter() {
        let mut d = egui::FontData::from_static(b);
        d.index = *i;
        f.font_data.insert(n.to_string(), Arc::new(d));
        nombres.push(n.to_string());
    }
    let p = f.families.entry(egui::FontFamily::Proportional).or_default();
    nombres.append(p);
    *p = nombres;
    f
}

pub const ALTO: usize = 48;

pub struct Rotulista(Vec<FontRef<'static>>);

impl Rotulista {
    pub fn nuevo() -> Self {
        Self(LEIDAS.iter().filter_map(|(_, i, b)| FontRef::try_from_slice_and_index(b, *i).ok()).collect())
    }

    /// Una tira de luces encendidas o apagadas, para que dé la vuelta sin fin.
    pub fn pintar(&self, texto: &str) -> (u32, Vec<u8>) {
        const LETRA: f32 = 16.0;
        const BASE: f32 = 37.0; // las filas de abajo son las que no tapan los marcadores
        const HUECO: f32 = 50.0;
        let (mut x, mut puntos) = (0.0, vec![]);
        for c in texto.chars() {
            let Some(f) = self.0.iter().find(|f| f.glyph_id(c).0 != 0) else { continue };
            let g = f.glyph_id(c).with_scale_and_position(PxScale::from(LETRA), point(x, BASE));
            if let Some(o) = f.outline_glyph(g) {
                let caja = o.px_bounds();
                o.draw(|gx, gy, v| puntos.push((caja.min.x as i32 + gx as i32, caja.min.y as i32 + gy as i32, v)));
            }
            x += f.as_scaled(LETRA).h_advance(f.glyph_id(c));
        }
        let ancho = ((x + HUECO).ceil() as usize).clamp(96, 8192);
        let mut rgba = [0, 0, 0, 255].repeat(ancho * ALTO);
        for (px, py, v) in puntos {
            if (0..ancho as i32).contains(&px) && (0..ALTO as i32).contains(&py) {
                let i = (py as usize * ancho + px as usize) * 4;
                let v = (((v - 0.25) * 2.0).clamp(0.0, 1.0) * 255.0) as u8;
                rgba[i..i + 3].iter_mut().for_each(|b| *b = (*b).max(v));
            }
        }
        (ancho as u32, rgba)
    }
}
