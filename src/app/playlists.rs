//! Las playlists: traídas de YouTube Music o Spotify con su enlace, o hechas aquí.

use super::{App, Pestana, pantalla::BLANCO};
use crate::{
    cancion::{Cancion, Playlist},
    locales,
    dibujo::{Lienzo, MARRON, VERDE, aleatorio, mezclar},
    red::parametro,
    youtube,
};
use anyhow::Result;
use egui::{Color32, Key, Rect, Sense, Stroke, Ui, vec2};
use rand::seq::SliceRandom;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq)]
pub enum Como {
    Ya,
    Mezclada,
    ALaCola,
}

impl Como {
    /// Para las pruebas.
    pub fn de(s: &str) -> Self {
        match s {
            "mezclada" => Self::Mezclada,
            "cola" => Self::ALaCola,
            _ => Self::Ya,
        }
    }
}

/// `yt:<lista>` o `sp:<lista>` si es el enlace de una playlist.
pub fn clave_de(enlace: &str) -> Option<String> {
    let enlace = enlace.trim();
    if enlace.contains("youtube.com/") || enlace.contains("youtu.be/") {
        // Las RD… son mezclas sin fin que YouTube inventa para cada uno, no una playlist.
        return parametro(enlace, "list").filter(|l| !l.is_empty() && !l.starts_with("RD")).map(|l| format!("yt:{l}"));
    }
    let resto = enlace.split_once("spotify:playlist:").or_else(|| enlace.split_once("spotify.com/")?.1.split_once("playlist/"))?.1;
    let id: String = resto.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    (!id.is_empty()).then(|| format!("sp:{id}"))
}

impl App {
    /// Con un enlace la trae; con cualquier otra cosa hace una vacía con ese nombre.
    pub(super) fn anadir_playlist(&mut self, s: &str) {
        let s = s.trim();
        if s.is_empty() || self.trayendo {
            return;
        }
        if let Some(de) = clave_de(s) {
            self.traer_playlist(de);
        } else if s.contains("://") {
            let s = self.t("Ese enlace no es de una playlist de YouTube Music o Spotify", "That link isn't a YouTube Music or Spotify playlist");
            self.avisar(s);
        } else {
            self.guardar_playlist(Playlist { nombre: s.into(), ..Default::default() });
        }
    }

    fn traer_playlist(&mut self, de: String) {
        let luego = |a: &mut App, r: Result<Playlist>| {
            a.trayendo = false;
            match r {
                Ok(p) if p.canciones.is_empty() => {
                    let s = a.t("Esa playlist está vacía o es privada", "That playlist is empty or private");
                    a.avisar(s);
                }
                Ok(p) => a.guardar_playlist(p),
                Err(e) => a.avisar(format!("{e:#}")),
            }
        };
        if let Some(id) = de.strip_prefix("sp:").map(str::to_owned) {
            if !self.sp_conectado {
                let s = self.t("Conecta antes tu Spotify, en su pestaña", "Connect your Spotify first, in its tab");
                return self.avisar(s);
            }
            self.con_spotify(move |s| Ok(Playlist { nombre: s.nombre_de_lista(&id)?, canciones: s.de_lista(&id)?, de }), luego);
        } else {
            self.aparte(
                move || {
                    let (nombre, canciones) = youtube::playlist(de.trim_start_matches("yt:"))?;
                    Ok(Playlist { nombre, canciones, de })
                },
                luego,
            );
        }
        self.trayendo = true;
        self.cambiar_pestana(Pestana::Playlists);
    }

    /// Si ya estaba, se queda con lo nuevo.
    pub(super) fn guardar_playlist(&mut self, p: Playlist) {
        let l = &mut self.guardado.playlists;
        self.playlist = match l.iter().position(|x| !p.de.is_empty() && x.de == p.de) {
            Some(i) => {
                l[i] = p;
                i
            }
            None => {
                l.push(p);
                l.len() - 1
            }
        };
        self.borrar_seguro = false;
        self.cambiado();
        self.cambiar_pestana(Pestana::Playlists);
    }

    pub(super) fn poner_playlist(&mut self, como: Como) {
        if let Some(p) = self.guardado.playlists.get(self.playlist) {
            self.poner_lista(p.canciones.clone(), como);
        }
    }

    pub(super) fn poner_lista(&mut self, mut l: Vec<Cancion>, como: Como) {
        if l.is_empty() {
            return;
        }
        if como == Como::Mezclada {
            l.shuffle(&mut rand::rng());
        }
        if como == Como::ALaCola {
            let s = format!("{}: {} {}", self.t("Añadida a la cola", "Added to the queue"), l.len(), self.t("canciones", "songs"));
            self.guardado.cola.extend(l);
            self.cambiado();
            // Sin nada puesto, empieza ya.
            if self.actual.is_none() {
                self.siguiente();
            }
            return self.avisar(s);
        }
        let primera = l.remove(0);
        // Lo que ya esperaba sigue detrás.
        self.guardado.cola.splice(0..0, l);
        self.pedir(primera, true);
    }

    fn meter_en_playlist(&mut self, i: usize, c: Cancion) {
        let Some(p) = self.guardado.playlists.get_mut(i) else { return };
        let esta = p.canciones.iter().any(|x| x.fuente == c.fuente);
        let nombre = p.nombre.clone();
        if !esta {
            p.canciones.push(c);
            self.cambiado();
        }
        let s = if esta { self.t("Ya estaba en", "It was already in") } else { self.t("Añadida a", "Added to") };
        self.avisar(format!("{s} {nombre}"));
    }

    /// Las hechas aquí se pueden cambiar; las de fuera se vuelven a traer enteras.
    pub(super) fn es_mia(&self, cual: usize) -> bool {
        self.guardado.playlists.get(cual).is_some_and(|p| p.de.is_empty())
    }

    /// Añade archivos, o todo lo que haya en una carpeta, a la playlist `cual`.
    pub(super) fn archivos_a_playlist(&mut self, cual: usize, elegir: impl FnOnce() -> Vec<PathBuf> + Send + 'static) {
        let trabajo = || {
            let mut l = vec![];
            for p in elegir() {
                if p.is_dir() {
                    let desde = l.len();
                    locales::recorrer(p, |tanda| {
                        l.extend(tanda);
                        true
                    });
                    l[desde..].sort_by(|a: &Cancion, b| format!("{:?}", a.fuente).cmp(&format!("{:?}", b.fuente)));
                } else if locales::es_audio(&p) {
                    l.push(locales::leer(&p));
                }
            }
            l
        };
        self.aparte(trabajo, move |a, l| {
            let Some(p) = a.guardado.playlists.get_mut(cual).filter(|_| !l.is_empty()) else { return };
            let antes = p.canciones.len();
            for c in l {
                if p.canciones.iter().all(|x| x.fuente != c.fuente) {
                    p.canciones.push(c);
                }
            }
            let (n, nombre) = (p.canciones.len() - antes, p.nombre.clone());
            a.cambiado();
            a.avisar(format!("{} {nombre}: {n}", a.t("Añadidas a", "Added to")));
        });
    }

    // ---------------------------------------------------------------- dibujo

    /// Poner, aleatorio y a la cola: lo que se puede hacer con cualquier lista entera.
    pub(super) fn botones_de_lista(&self, ui: &mut Ui) -> Option<Como> {
        let mut r = None;
        let b = egui::Button::new(egui::RichText::new(format!("▶ {}", self.t("Poner", "Play all"))).color(BLANCO)).fill(VERDE);
        if ui.add(b).clicked() {
            r = Some(Como::Ya);
        }
        // El hueco de delante es para el dibujo.
        let b = ui.button(format!("        {}", self.t("Aleatorio", "Shuffle")));
        let alto = b.rect.height();
        aleatorio(ui.painter(), b.rect.left_center() + vec2(alto * 0.62, 0.0), alto / 62.0, MARRON);
        if b.on_hover_text(self.t("Poner la playlist en un orden distinto cada vez", "Play the playlist in a different order each time")).clicked() {
            r = Some(Como::Mezclada);
        }
        if ui.button(self.t("A la cola", "Add all to queue")).clicked() {
            r = Some(Como::ALaCola);
        }
        r
    }

    pub(super) fn cabecera_playlists(&mut self, ui: &mut Ui, l: &Lienzo) {
        let mut s = self.textos.remove(&Pestana::Playlists).unwrap_or_default();
        let mut ir = false;
        ui.horizontal(|ui| {
            let pista = self.t("Pega el enlace de una playlist, o un nombre para una nueva", "Paste a playlist link, or type a name for a new one");
            let caja = egui::TextEdit::singleline(&mut s)
                .hint_text(egui::RichText::new(pista).color(Color32::from_rgb(178, 168, 164)))
                .desired_width(ui.available_width() - 200.0 * l.esc)
                .margin(vec2(18.0, 12.0) * l.esc);
            let r = ui.add(caja);
            ir = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let b = egui::Button::new(egui::RichText::new(self.t("Añadir", "Add")).color(BLANCO)).fill(VERDE);
            ir |= ui.add_sized(vec2(ui.available_width() - 8.0 * l.esc, r.rect.height()), b).clicked();
        });
        if ir {
            self.anadir_playlist(&s);
        } else {
            self.textos.insert(Pestana::Playlists, s);
        }
        if self.trayendo {
            ui.spinner();
        }
        if self.guardado.playlists.is_empty() {
            return;
        }
        let mut abrir = None;
        egui::ScrollArea::horizontal().id_salt("playlists").auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal(|ui| {
                for (i, p) in self.guardado.playlists.iter().enumerate() {
                    let nombre: String = if p.nombre.chars().count() > 26 { p.nombre.chars().take(25).chain(['…']).collect() } else { p.nombre.clone() };
                    if ui.selectable_label(i == self.playlist, format!("{nombre} ({})", p.canciones.len())).clicked() {
                        abrir = Some(i);
                    }
                }
            });
        });
        if let Some(i) = abrir {
            self.playlist = i;
            self.elegida = 0;
            self.borrar_seguro = false;
        }
        let Some(p) = self.guardado.playlists.get(self.playlist) else { return };
        let (de, hay) = (p.de.clone(), !p.canciones.is_empty());
        ui.horizontal_wrapped(|ui| {
            if hay && let Some(como) = self.botones_de_lista(ui) {
                self.poner_playlist(como);
            }
            if de.is_empty() {
                let cual = self.playlist;
                if ui.button(format!("+ {}", self.t("Archivos", "Files"))).on_hover_text(self.t("Añadir canciones de tu PC", "Add songs from your PC")).clicked() {
                    self.archivos_a_playlist(cual, || rfd::FileDialog::new().add_filter("♪", &locales::EXTENSIONES).pick_files().unwrap_or_default());
                }
                if ui.button(format!("+ {}", self.t("Carpeta", "Folder"))).on_hover_text(self.t("Añadir todas las canciones de una carpeta", "Add every song in a folder")).clicked() {
                    self.archivos_a_playlist(cual, || rfd::FileDialog::new().pick_folder().into_iter().collect());
                }
            }
            if !de.is_empty() && !self.trayendo && ui.button("⟳").on_hover_text(self.t("Actualizar", "Refresh")).clicked() {
                self.traer_playlist(de);
            }
            let s = if self.borrar_seguro { self.t("¿Borrarla de verdad?", "Really delete?") } else { self.t("Borrar", "Delete") };
            if ui.button(s).clicked() {
                if self.borrar_seguro {
                    self.guardado.playlists.remove(self.playlist);
                    self.playlist = self.playlist.min(self.guardado.playlists.len().saturating_sub(1));
                    self.elegida = 0;
                    self.cambiado();
                }
                self.borrar_seguro = !self.borrar_seguro;
            }
        });
    }

    /// El «+» de la ficha: mete la canción elegida en una playlist.
    pub(super) fn boton_a_playlist(&mut self, ui: &mut Ui, l: &Lienzo) {
        let (c, radio) = (l.p(1138.0, 252.0), 25.0 * l.esc);
        let b = ui.interact(Rect::from_center_size(c, vec2(2.0, 2.0) * radio), ui.scope_id().with("a-playlist"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let p = ui.painter();
        p.circle(c, radio, if b.hovered() { mezclar(VERDE, BLANCO, 0.75) } else { BLANCO }, Stroke::new(3.0 * l.esc, VERDE));
        for v in [vec2(11.0, 0.0), vec2(0.0, 11.0)] {
            p.line_segment([c - v * l.esc, c + v * l.esc], Stroke::new(5.0 * l.esc, VERDE));
        }
        let mut en = None;
        egui::Popup::menu(&b).show(|ui| {
            Self::estilo(ui, l);
            ui.set_max_width(520.0 * l.esc);
            egui::ScrollArea::vertical().max_height(620.0 * l.esc).show(ui, |ui| {
                for (i, p) in self.guardado.playlists.iter().enumerate() {
                    if ui.button(&p.nombre).clicked() {
                        en = Some(i);
                    }
                }
                if ui.button(format!("+ {}", self.t("Playlist nueva", "New playlist"))).clicked() {
                    en = Some(self.guardado.playlists.len());
                }
            });
        });
        b.on_hover_text(self.t("Añadir a una playlist", "Add to a playlist"));
        let Some(i) = en else { return };
        let c = if self.pestana == Pestana::Juego { self.cancion_del_juego(self.elegida) } else { self.cancion_en(self.elegida).cloned() };
        let Some(c) = c else { return };
        if i == self.guardado.playlists.len() {
            let nombre = format!("{} {}", self.t("Mi playlist", "My playlist"), i + 1);
            self.guardado.playlists.push(Playlist { nombre, ..Default::default() });
        }
        self.meter_en_playlist(i, c);
    }
}

#[cfg(test)]
mod pruebas {
    use super::clave_de;

    #[test]
    fn enlaces() {
        let c = |s| clave_de(s).unwrap_or_default();
        assert_eq!(c("https://music.youtube.com/playlist?list=PLabc-_1&si=x"), "yt:PLabc-_1");
        assert_eq!(c("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=PLabc"), "yt:PLabc");
        assert_eq!(c("https://music.youtube.com/watch?v=a&list=RDAMVMa"), "");
        assert_eq!(c("https://open.spotify.com/intl-es/playlist/37i9dQZF1DX?si=1"), "sp:37i9dQZF1DX");
        assert_eq!(c("spotify:playlist:37i9"), "sp:37i9");
        assert_eq!(c("https://open.spotify.com/track/37i9"), "");
        assert_eq!(c("Mis favoritas"), "");
    }
}
