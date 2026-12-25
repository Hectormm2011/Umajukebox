//! El apartado de Mods: añadirlos, decir qué hace cada uno y quitarlos.

use super::{App, Datos, Panel, Personaje, Traje, pantalla::{BLANCO, GRIS}};
use crate::{
    dibujo::{Lienzo, VERDE, texto},
    mods::{self, Mod, PRIMERO, Uso},
};
use egui::{Align2, Color32, Stroke, Ui, vec2};
use std::path::{Path, PathBuf};

/// Mete en las listas de personajes y trajes los de los mods.
pub(super) fn meter(datos: &mut Datos, mods: &[Mod]) {
    datos.personajes.retain_mut(|p| {
        p.trajes.retain(|t| !t.id.starts_with("mod:"));
        p.id < PRIMERO
    });
    for m in mods.iter().filter(|m| m.activo) {
        match m.uso {
            Uso::Personaje if m.modelo.is_some() => datos.personajes.push(Personaje {
                id: m.id(),
                nombre: m.nombre.clone(),
                nombre_en: String::new(),
                nombre_jp: String::new(),
                color: "#6fc3ff".into(),
                comentarios: vec![],
                comentarios_en: vec![],
                comentarios_jp: vec![],
                sin_chibi: true,
                trajes: vec![],
            }),
            Uso::Traje => {
                if let Some(p) = datos.personajes.iter_mut().find(|p| p.id == m.uma) {
                    p.trajes.push(Traje { id: m.traje(), nombre_en: m.nombre.clone(), nombre_jp: m.nombre.clone() });
                }
            }
            _ => {}
        }
    }
}

/// Si al soltarlo en la ventana es para los mods y no una canción.
pub(super) fn parece(f: &Path) -> bool {
    if f.is_dir() {
        return mods::es_carpeta_de_mod(f);
    }
    let e = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    ["glb", "vrm", "zip", "7z", "rar"].contains(&e.as_str()) || crate::comprimidos::cabeza(f).starts_with(b"UnityFS") || mods::es_imagen(f)
}

impl App {
    /// Los archivos del juego que hay que cambiar para el personaje `id` con ese traje, y el modelo que se
    /// pone en su lugar, si lo hay, con su tamaño.
    pub(super) fn con_que_mods(&self, id: u32, traje: &str) -> (Vec<(String, PathBuf)>, Option<(PathBuf, f32)>) {
        let activos = || self.mods.iter().filter(|m| m.activo);
        let puesto = activos().find(|m| m.uso == Uso::Traje && m.traje() == traje);
        let suyo = activos().find(|m| m.uso == Uso::Personaje && m.id() == id).or(puesto);
        let cambia = activos().filter(|m| m.uso == Uso::Sustituir);
        let modelo = suyo.or_else(|| cambia.clone().find(|m| m.uma == id && m.modelo.is_some()));
        // El del traje, el último: si dos cambian lo mismo, manda él.
        let mut l: Vec<(String, PathBuf)> = vec![];
        for (a, r) in cambia.chain(puesto).flat_map(|m| m.piezas_para(id)) {
            l.retain(|x| x.0 != a);
            l.push((a, r));
        }
        (l, modelo.and_then(|m| Some((m.ruta()?, m.escala))))
    }

    pub(super) fn anadir_mods(&mut self, elegir: impl FnOnce() -> Vec<PathBuf> + Send + 'static) {
        let (carpeta, d, region, juego) = (self.en.join("mods"), self.despensa.clone(), self.guardado.juego.clone(), self.datos.juego.clone());
        let trabajo = move || {
            let l = elegir();
            if l.is_empty() {
                return Ok(vec![]);
            }
            mods::anadir(&carpeta, l, |l| d.identificar(&region, &juego, l))
        };
        self.aparte(trabajo, |a, r| match r {
            Ok(l) if l.is_empty() => {}
            Ok(l) => {
                a.mods = mods::leer(&a.en.join("mods"));
                meter(&mut a.datos, &a.mods);
                let mut n: Vec<&str> = l.iter().map(|m| m.nombre.as_str()).collect();
                n.dedup();
                let mas = if n.len() > 3 { format!(" (+{})", n.len() - 3) } else { String::new() };
                a.avisar(format!("{} {}{mas}", a.t("Mod añadido:", "Mod added:"), n[..n.len().min(3)].join(", ")));
                a.ver_mod(l.iter().find(|m| m.activo).unwrap_or(&l[0]));
            }
            Err(e) => a.avisar(format!("{e:#}")),
        });
    }

    /// Pone a bailar a quien lo lleva.
    fn ver_mod(&mut self, m: &Mod) {
        let id = match m.uso {
            Uso::Personaje => m.id(),
            // El que baila, si también lo cambia.
            _ if m.uma < 1000 && m.piezas_para(self.personaje).next().is_some() => self.personaje,
            _ if m.uma < 1000 => m.alguno().unwrap_or(0),
            _ => m.uma,
        };
        if self.datos.personajes.iter().any(|p| p.id == id) {
            self.guardado.personaje = Some(id);
            self.personaje = id;
            let suyos = m.trajes_de(id);
            if m.uso == Uso::Traje {
                self.guardado.trajes.insert(id, m.traje());
            } else if m.uso == Uso::Sustituir && !suyos.is_empty() && !suyos.contains(self.guardado.trajes.get(&id).unwrap_or(&String::new())) {
                // Uno de los que cambia, si se lo puede poner.
                let p = self.datos.personajes.iter().find(|p| p.id == id);
                if let Some(t) = p.and_then(|p| p.trajes.iter().find(|t| suyos.contains(&t.id))).map(|t| t.id.clone()) {
                    self.guardado.trajes.insert(id, t);
                }
            }
            self.cambiado();
        }
        self.cargar_personaje();
    }

    pub(super) fn mod_cambiado(&mut self, i: usize) {
        let Some(m) = self.mods.get(i).cloned() else { return };
        if let Err(e) = m.guardar() {
            self.avisar(format!("{e:#}"));
        }
        self.mods_cambiados();
        if m.activo {
            self.ver_mod(&m);
        }
    }

    fn mods_cambiados(&mut self) {
        meter(&mut self.datos, &self.mods);
        if !self.datos.personajes.iter().any(|p| p.id == self.personaje) {
            self.personaje = self.datos.personajes[0].id;
            self.guardado.personaje = None;
            self.cambiado();
        }
        self.cargar_personaje();
    }

    /// El modelo que está bailando, para abrirlo en Blender y hacer uno a partir de él.
    fn exportar_modelo(&mut self) {
        let (id, traje) = (self.personaje, self.traje.clone());
        let entero = self.guardado.modelo_normal || self.ficha().sin_chibi;
        let cual = match (entero, traje.is_empty()) {
            (false, true) => format!("chibis/{id}"),
            (false, false) => format!("trajes/{id}_{traje}"),
            (true, true) => format!("normales/{id}"),
            (true, false) => format!("normales/{id}_{traje}"),
        };
        let nombre = self.nombre(self.ficha()).to_owned();
        let (d, region, juego, vez) = (self.despensa.clone(), self.guardado.juego.clone(), self.datos.juego.clone(), self.vez);
        let trabajo = move || {
            let Some(a) = rfd::FileDialog::new().add_filter("glTF", &["glb"]).set_file_name(format!("{nombre}.glb")).save_file() else { return Ok(false) };
            std::fs::copy(d.traer(&region, &juego, &cual, vez)?, a)?;
            anyhow::Ok(true)
        };
        self.aparte(trabajo, |a, r| match r {
            Ok(true) => a.avisar(a.t("Guardado. Ábrelo con Blender y, cuando lo cambies, añádelo aquí.", "Saved. Open it in Blender and add it here once you've changed it.").to_owned()),
            Ok(false) => {}
            Err(e) => a.avisar(format!("{e:#}")),
        });
    }

    pub(super) fn panel_mods(&mut self, ui: &mut Ui, l: &Lienzo) {
        ui.horizontal_wrapped(|ui| {
            let b = egui::Button::new(egui::RichText::new(format!("+ {}", self.t("Añadir", "Add"))).color(BLANCO)).fill(VERDE);
            if ui.add(b).clicked() {
                self.anadir_mods(|| rfd::FileDialog::new().pick_files().unwrap_or_default());
            }
            if ui.button(self.t("Carpeta", "Folder")).on_hover_text(self.t("Añade un mod que ya está descomprimido", "Adds a mod you've already unzipped")).clicked() {
                self.anadir_mods(|| rfd::FileDialog::new().pick_folders().unwrap_or_default());
            }
            if ui.button(self.t("Abrir la carpeta", "Open the folder")).clicked() {
                let d = self.en.join("mods");
                let _ = std::fs::create_dir_all(&d);
                let _ = std::process::Command::new("explorer").arg(d).spawn();
            }
            // Los de los mods ya son archivos de la persona.
            if self.personaje < PRIMERO && !self.traje.starts_with("mod:") {
                let b = ui.button(self.t("Guardar el que baila", "Save the dancer"));
                if b.on_hover_text(self.t("Lo guarda como .glb para cambiarlo con Blender", "Saves it as a .glb you can edit in Blender")).clicked() {
                    self.exportar_modelo();
                }
            }
        });
        ui.add(egui::Label::new(egui::RichText::new(self.t(
            "Valen modelos .glb y .vrm, y los mods del juego vengan como vengan: en .zip, .7z o .rar, en carpetas o sueltos. También puedes arrastrarlos a la ventana.",
            "You can add .glb and .vrm models, and mods made for the game however they come: .zip, .7z, .rar, folders or loose files. You can also drop them on the window.",
        )).size(27.0 * l.esc).color(GRIS)).wrap());
        let (mut cambiado, mut quitar, mut ver) = (None, None, None);
        let actual = (self.personaje < PRIMERO).then_some(self.personaje);
        let mut lista = std::mem::take(&mut self.mods);
        egui::ScrollArea::vertical().id_salt("mods").auto_shrink(false).show(ui, |ui| {
            for (i, m) in lista.iter_mut().enumerate() {
                let marco = egui::Frame::new().fill(BLANCO).stroke(Stroke::new(1.0, Color32::from_rgb(232, 224, 220))).corner_radius(l.radio(16.0)).inner_margin(18.0 * l.esc);
                marco.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut m.activo, "").on_hover_text(self.t("Encendido o apagado", "On or off")).changed() {
                            cambiado = Some(i);
                        }
                        let ancho = ui.available_width() - 330.0 * l.esc;
                        if ui.add(egui::TextEdit::singleline(&mut m.nombre).desired_width(ancho).margin(vec2(14.0, 10.0) * l.esc)).lost_focus() {
                            cambiado = Some(i);
                        }
                        if ui.add_enabled(m.activo, egui::Button::new(self.t("Ver", "View"))).clicked() {
                            ver = Some(i);
                        }
                        let seguro = self.borrar_mod.as_ref() == Some(&m.carpeta);
                        if ui.button(if seguro { self.t("¿Seguro?", "Sure?") } else { self.t("Borrar", "Delete") }).clicked() {
                            if seguro { quitar = Some(i) } else { self.borrar_mod = Some(m.carpeta.clone()) }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        let usos = [
                            (Uso::Personaje, self.t("Personaje nuevo", "New character"), m.modelo.is_some()),
                            (Uso::Traje, self.t("Traje nuevo", "New outfit"), m.modelo.is_some() || m.uma >= 1000 && m.cuerpo().is_some()),
                            (Uso::Sustituir, self.t("Sustituir", "Replace"), true),
                        ];
                        for (u, s, _) in usos.into_iter().filter(|u| u.2) {
                            if ui.selectable_label(m.uso == u, s).clicked() && m.uso != u {
                                m.uso = u;
                                if m.uma == 0 && m.modelo.is_some() {
                                    m.uma = actual.unwrap_or(0);
                                }
                                cambiado = Some(i);
                            }
                        }
                        let cuantos = if m.uma < 1000 { m.cuantos() } else { 0 };
                        if cuantos > 0 {
                            ui.label(format!("→ {cuantos} {}", if cuantos == 1 { self.t("personaje", "character") } else { self.t("personajes", "characters") }));
                        } else if m.uso == Uso::Sustituir && m.uma < 1000 && !m.piezas.is_empty() {
                            ui.label(format!("→ {}", self.t("todos los personajes", "every character")));
                        }
                        if m.uso != Uso::Personaje && m.uma >= 1000 {
                            let quien = self.datos.personajes.iter().find(|p| p.id == m.uma).map(|p| self.nombre(p).to_owned());
                            ui.label(match quien {
                                Some(n) => format!("→ {n}"),
                                None => format!("→ {} ({})", m.uma, self.t("no está en este juego", "not in this game")),
                            });
                        }
                    });
                    if m.modelo.is_some() {
                        ui.horizontal(|ui| {
                            ui.label(self.t("Tamaño", "Size"));
                            let r = ui.add(egui::Slider::new(&mut m.escala, 0.5..=1.5).show_value(false));
                            if r.drag_stopped() || r.changed() && !r.dragged() {
                                cambiado = Some(i);
                            }
                            if m.uso != Uso::Personaje && let Some(a) = actual.filter(|a| *a != m.uma) {
                                let n = self.datos.personajes.iter().find(|p| p.id == a).map(|p| self.nombre(p).to_owned()).unwrap_or_default();
                                if ui.button(format!("{} {n}", self.t("Que sea para", "Make it for"))).clicked() {
                                    m.uma = a;
                                    cambiado = Some(i);
                                }
                            }
                        });
                    } else if m.uso == Uso::Sustituir && !m.piezas.values().any(|a| a.contains("/mini/")) {
                        let s = self.t("Se ve con los modelos en «Normal»", "Shown when models are set to “Normal”");
                        ui.label(egui::RichText::new(s).size(27.0 * l.esc).color(GRIS));
                    }
                });
            }
            if lista.is_empty() {
                let s = self.t("Todavía no tienes ninguno.", "You don't have any yet.");
                let r = ui.available_rect_before_wrap();
                texto(ui, r.center_top() + vec2(0.0, 120.0 * l.esc), Align2::CENTER_CENTER, s, l.letra(34.0), GRIS, r.width());
            }
        });
        self.mods = lista;
        if let Some(i) = quitar {
            let m = self.mods.remove(i);
            self.borrar_mod = None;
            if let Err(e) = std::fs::remove_dir_all(&m.carpeta) {
                self.avisar(format!("{}: {e}", self.t("No he podido borrarlo del todo", "It couldn't be fully deleted")));
            }
            self.mods_cambiados();
        } else if let Some(i) = cambiado {
            self.mod_cambiado(i);
        } else if let Some(i) = ver {
            let m = self.mods[i].clone();
            self.ver_mod(&m);
            self.panel = Some(Panel::Trajes);
        }
    }
}
