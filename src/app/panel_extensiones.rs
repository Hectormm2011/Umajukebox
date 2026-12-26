//! El apartado de extensiones del navegador interno: elegirlas de Chrome o Edge, abrir sus opciones y quitarlas.

use super::{App, Panel, pantalla::{BLANCO, GRIS}};
use crate::{
    dibujo::{Lienzo, VERDE},
    extensiones::{self, Extension},
    reproductor::Orden,
};
use egui::{Color32, Stroke, Ui};
use std::path::PathBuf;

impl App {
    fn carpeta_de_extensiones(&self) -> PathBuf {
        self.en.join("extensiones")
    }

    /// Abre el panel y mira qué hay: las puestas y las de los navegadores de la persona.
    pub(super) fn ver_extensiones(&mut self) {
        self.panel = Some(Panel::Extensiones);
        let (en, idioma) = (self.carpeta_de_extensiones(), self.guardado.idioma);
        self.aparte(move || (extensiones::puestas(&en, idioma), extensiones::de_los_navegadores(idioma)), |a, r| (a.extensiones, a.extensiones_fuera) = r);
    }

    /// Han cambiado: el navegador las lee al abrirse. Si está sonando algo suyo, no se corta.
    fn extensiones_cambiadas(&mut self) {
        self.yt_vieja = self.yt.is_some();
        if self.yt_vieja && !self.suena_yt() {
            self.cerrar_yt();
        }
        self.ver_extensiones();
    }

    fn anadir_extension(&mut self, elegir: impl FnOnce() -> Option<(PathBuf, Option<String>)> + Send + 'static) {
        let (en, idioma) = (self.carpeta_de_extensiones(), self.guardado.idioma);
        let trabajo = move || elegir().map(|(de, id)| extensiones::anadir(&en, &de, id.as_deref(), idioma)).transpose();
        self.aparte(trabajo, |a, r| match r {
            Ok(None) => {}
            Ok(Some(e)) => {
                a.extensiones_mal.remove(&e.id);
                a.extensiones_cambiadas();
                let s = a.t("Extensión añadida:", "Extension added:");
                let luego = if a.yt_vieja { format!(". {}", a.t("Funcionará desde la próxima canción de YouTube", "It'll work from the next YouTube song")) } else { String::new() };
                a.avisar(format!("{s} {}{luego}", e.nombre));
            }
            Err(e) => a.avisar(format!("{e:#}")),
        });
    }

    fn opciones_de_extension(&mut self, e: &Extension) {
        let Some(pagina) = e.opciones.clone() else { return };
        // La recién puesta aún no está en el navegador que suena.
        if self.yt_vieja {
            return self.avisar(self.t("Funcionará desde la próxima canción de YouTube", "It'll work from the next YouTube song"));
        }
        match self.abrir_yt() {
            Ok(y) => {
                let _ = y.mandar(&Orden::Opciones { carpeta: e.id.clone(), pagina, titulo: e.nombre.clone() });
            }
            Err(e) => self.avisar(format!("{e:#}")),
        }
    }

    pub(super) fn panel_extensiones(&mut self, ui: &mut Ui, l: &Lienzo) {
        let nota = |s: &str| egui::Label::new(egui::RichText::new(s).size(27.0 * l.esc).color(GRIS)).wrap();
        ui.add(nota(self.t(
            "Para el navegador de YouTube Music. Instálalas en tu Chrome o Edge desde la tienda y añádelas aquí. También valen archivos .zip y .crx.",
            "For the YouTube Music browser. Install them from the store in your Chrome or Edge, then add them here. .zip and .crx files work too.",
        )));
        ui.horizontal_wrapped(|ui| {
            if ui.button("Chrome Web Store").on_hover_text(self.t("La abre en tu navegador", "Opens it in your browser")).clicked() {
                crate::abrir_web("https://chromewebstore.google.com/category/extensions");
            }
            if ui.button(self.t("Volver a mirar", "Look again")).clicked() {
                self.ver_extensiones();
            }
            if ui.button(self.t("Archivo", "File")).clicked() {
                self.anadir_extension(|| rfd::FileDialog::new().add_filter("Chrome", &["zip", "crx"]).pick_file().map(|f| (f, None)));
            }
            if ui.button(self.t("Carpeta", "Folder")).clicked() {
                self.anadir_extension(|| rfd::FileDialog::new().pick_folder().map(|f| (f, None)));
            }
        });
        ui.add(nota(self.t(
            "Una extensión puede ver y cambiar lo que haces en esa ventana, también en tu cuenta: añade solo las de confianza. Algunas pueden hacer que YouTube no suene.",
            "An extension can see and change what you do in that window, including your account: only add ones you trust. Some may stop YouTube from playing.",
        )));
        let (mut poner, mut quitar, mut ver) = (None, None, None);
        let (puestas, fuera) = (std::mem::take(&mut self.extensiones), std::mem::take(&mut self.extensiones_fuera));
        let marco = || egui::Frame::new().fill(BLANCO).stroke(Stroke::new(1.0, Color32::from_rgb(232, 224, 220))).corner_radius(l.radio(16.0)).inner_margin(18.0 * l.esc);
        let fila = |ui: &mut Ui, e: &Extension, pie: String, botones: &mut dyn FnMut(&mut Ui)| {
            marco().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        botones(ui);
                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.add(egui::Label::new(&e.nombre).truncate());
                            ui.add(egui::Label::new(egui::RichText::new(pie).size(27.0 * l.esc).color(GRIS)).wrap());
                        });
                    });
                });
            });
        };
        let verde = |s: &str| egui::Button::new(egui::RichText::new(s).color(BLANCO)).fill(VERDE);
        egui::ScrollArea::vertical().id_salt("extensiones").auto_shrink(false).show(ui, |ui| {
            for e in &puestas {
                let mal = self.extensiones_mal.contains(&e.id);
                let pie = if mal { self.t("No funciona aquí", "Doesn't work here").to_owned() } else { e.version.clone() };
                fila(ui, e, pie, &mut |ui| {
                    if ui.button(self.t("Quitar", "Remove")).clicked() {
                        quitar = Some(e.clone());
                    }
                    if !mal && e.opciones.is_some() && ui.button(self.t("Opciones", "Options")).clicked() {
                        ver = Some(e.clone());
                    }
                    if let Some(n) = fuera.iter().find(|x| x.id == e.id && x.version != e.version)
                        && ui.add(verde(self.t("Actualizar", "Update"))).on_hover_text(n.version.as_str()).clicked()
                    {
                        poner = Some(n.clone());
                    }
                });
            }
            let otras: Vec<_> = fuera.iter().filter(|e| !puestas.iter().any(|p| p.id == e.id)).collect();
            if !otras.is_empty() {
                ui.heading(self.t("En tus navegadores", "In your browsers"));
            } else if puestas.is_empty() {
                ui.label(self.t("No he encontrado ninguna en Chrome, Edge ni Brave.", "None found in Chrome, Edge or Brave."));
            }
            for e in otras {
                fila(ui, e, format!("{} · {}", e.de, e.version), &mut |ui| {
                    if ui.add(verde(self.t("Añadir", "Add"))).clicked() {
                        poner = Some(e.clone());
                    }
                });
            }
        });
        (self.extensiones, self.extensiones_fuera) = (puestas, fuera);
        if let Some(e) = poner {
            self.anadir_extension(move || Some((e.ruta, Some(e.id))));
        } else if let Some(e) = quitar {
            if let Err(e) = std::fs::remove_dir_all(&e.ruta) {
                self.avisar(format!("{}: {e}", self.t("No he podido borrarlo del todo", "It couldn't be fully deleted")));
            }
            self.extensiones_mal.remove(&e.id);
            self.extensiones_cambiadas();
        } else if let Some(e) = ver {
            self.opciones_de_extension(&e);
        }
    }

    /// Para las pruebas: `extension poner|quitar|opciones <carpeta o id>` o `extension contar`.
    pub(super) fn guion_extension(&mut self, dato: &str) {
        let (que, cual) = dato.split_once(' ').unwrap_or((dato, ""));
        let suya = self.extensiones.iter().find(|e| e.id == cual).cloned();
        match (que, suya) {
            ("poner", _) => {
                let de = PathBuf::from(cual);
                self.anadir_extension(move || Some((de, None)));
            }
            ("quitar", Some(e)) => {
                let _ = std::fs::remove_dir_all(&e.ruta);
                self.extensiones_cambiadas();
            }
            ("opciones", Some(e)) => self.opciones_de_extension(&e),
            ("contar", _) => println!("extensiones: {} puestas, {} en los navegadores", self.extensiones.len(), self.extensiones_fuera.len()),
            _ => println!("extension {dato}: no está"),
        }
    }
}
