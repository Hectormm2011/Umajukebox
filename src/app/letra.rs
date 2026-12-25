//! La letra en la pantalla de la caja: buscarla, seguir la canción y dibujarla.

use super::{App, Fuente, pantalla::{BLANCO, GRIS}};
use crate::{
    cancion::Idioma,
    dibujo::{Lienzo, MARRON, VERDE, mezclar},
    letras::{self, Letra},
    youtube,
};
use egui::{Align, Color32, CursorIcon, Rect, Sense, Stroke, StrokeKind, Ui, pos2, text::LayoutJob, vec2};
use std::{hash::{DefaultHasher, Hash, Hasher}, path::PathBuf};

#[derive(Default)]
pub(super) enum Estado {
    #[default]
    Nada,
    Buscando,
    /// Con lo que se dice en su lugar.
    NoHay(String),
    Lista(Box<Letra>),
}

/// La letra de la canción a la vista.
#[derive(Default)]
pub(super) struct DeLaCancion {
    clave: String,
    pub(super) estado: Estado,
    traduciendo: bool,
    /// El idioma que no se ha podido traducir, para no pedirlo sin parar.
    sin_traducir: Option<&'static str>,
    con_romaji: bool,
    /// Por dónde va el desplazamiento, en versos y con decimales.
    va: f32,
    /// Dónde empiezan los botones: hasta ahí puede llegar el aviso de su izquierda.
    botones: f32,
}

impl App {
    fn idioma_de_traduccion(&self) -> &'static str {
        match self.guardado.idioma {
            Idioma::Espanol => "es",
            Idioma::Ingles => "en",
            Idioma::Japones => "ja",
        }
    }

    fn archivo_de_letra(&self, clave: &str) -> PathBuf {
        let mut h = DefaultHasher::new();
        clave.hash(&mut h);
        self.en.join("letras").join(format!("{:016x}.json", h.finish()))
    }

    fn guardar_letra(&self) {
        let Estado::Lista(l) = &self.letra.estado else { return };
        let ruta = self.archivo_de_letra(&self.letra.clave);
        let r = std::fs::create_dir_all(ruta.parent().unwrap()).and_then(|_| std::fs::write(&ruta, serde_json::to_vec(l).unwrap_or_default()));
        if let Err(e) = r {
            eprintln!("letra: {e}");
        }
    }

    /// Que haya letra, romaji y traducción de lo que suena, si están pedidos. Se llama en cada fotograma.
    pub(super) fn atender_letra(&mut self) {
        if !self.guardado.letra {
            return;
        }
        let Some(c) = self.a_la_vista() else {
            self.letra = DeLaCancion::default();
            return;
        };
        let clave = Self::clave_likes(&c).unwrap_or_else(|| match &c.fuente {
            Fuente::Archivo(p) => p.to_string_lossy().into_owned(),
            _ => format!("{}\n{}\n{:.0}", c.titulo, c.artista, c.duracion),
        });
        if clave != self.letra.clave {
            self.letra = DeLaCancion { clave: clave.clone(), ..Default::default() };
            let guardada = std::fs::read(self.archivo_de_letra(&clave)).ok().and_then(|b| serde_json::from_slice::<Letra>(&b).ok());
            if let Some(l) = guardada.filter(|l| !l.versos.is_empty()) {
                self.letra.estado = Estado::Lista(Box::new(l));
            } else {
                self.letra.estado = Estado::Buscando;
                let del_juego = clave.strip_prefix("juego:").and_then(|id| self.datos.canciones.iter().find(|x| x.id.to_string() == id));
                let del_juego = del_juego.map(|x| (x.id, x.letra, x.titulo_jp.clone(), x.titulo_en.clone()));
                let (d, region, juego) = (self.despensa.clone(), self.guardado.juego.clone(), self.datos.juego.clone());
                let buscar = move || {
                    let Some((id, suya, jp, en)) = del_juego else {
                        let video = if let Fuente::YouTube(v) = &c.fuente { Some(v.clone()) } else { None };
                        return letras::buscar_letra(&c, video.as_deref());
                    };
                    if suya {
                        match d.traer(&region, &juego, &format!("letras/{id}"), 0).and_then(|r| letras::del_juego(&r)) {
                            Ok(l) => return Ok(Some(l)),
                            Err(e) => eprintln!("letra del juego: {e:#}"),
                        }
                    }
                    let completa = youtube::buscar_del_juego(if jp.is_empty() { &en } else { &jp }, &en)?;
                    let video = if let Fuente::YouTube(v) = &completa.fuente { v.clone() } else { String::new() };
                    Ok(letras::buscar_letra(&completa, Some(&video))?.map(|mut l| {
                        l.de_la_completa = l.con_tiempos && (completa.duracion - c.duracion).abs() > 3.0;
                        l
                    }))
                };
                self.aparte(buscar, move |a, r| {
                    if a.letra.clave != clave {
                        return;
                    }
                    a.letra.estado = match r {
                        Ok(Some(l)) => Estado::Lista(Box::new(l)),
                        Ok(None) => Estado::NoHay(a.t("No he encontrado la letra de esta canción", "No lyrics found for this song").into()),
                        Err(e) => {
                            eprintln!("letra: {e:#}");
                            Estado::NoHay(a.t("No he podido buscar la letra", "The lyrics couldn't be looked up").into())
                        }
                    };
                    a.guardar_letra();
                });
            }
        }
        let idioma = self.idioma_de_traduccion();
        let Estado::Lista(l) = &self.letra.estado else { return };
        if self.guardado.letra_romaji && !self.letra.con_romaji && l.es_japonesa() {
            self.letra.con_romaji = true;
            let (mut l, clave) = ((**l).clone(), self.letra.clave.clone());
            self.aparte(
                move || {
                    l.poner_romaji();
                    l.romaji
                },
                move |a, r| {
                    if let Estado::Lista(l) = &mut a.letra.estado
                        && a.letra.clave == clave
                    {
                        l.romaji = r;
                    }
                },
            );
        }
        let Estado::Lista(l) = &self.letra.estado else { return };
        if self.guardado.letra_traducida && !self.letra.traduciendo && self.letra.sin_traducir != Some(idioma) && !l.traducciones.contains_key(idioma) {
            self.letra.traduciendo = true;
            let (l, clave) = ((**l).clone(), self.letra.clave.clone());
            self.aparte(
                move || letras::traducir(&l, idioma),
                move |a, r| {
                    if a.letra.clave != clave {
                        return;
                    }
                    a.letra.traduciendo = false;
                    match (r, &mut a.letra.estado) {
                        (Ok(t), Estado::Lista(l)) => {
                            l.traducciones.insert(idioma.into(), t);
                            a.guardar_letra();
                        }
                        (Err(e), _) => {
                            a.letra.sin_traducir = Some(idioma);
                            a.avisar(format!("{e:#}"));
                        }
                        _ => {}
                    }
                },
            );
        }
    }

    // ---------------------------------------------------------------- dibujo

    /// «Letra», arriba a la derecha de la pantalla; con ella puesta, también sus opciones.
    pub(super) fn botones_de_letra(&mut self, ui: &mut Ui, l: &Lienzo) {
        let puesta = self.guardado.letra;
        let mut x = 1108.0;
        let opciones = [
            (0, self.t("Letra", "Lyrics"), puesta, self.t("Ver la letra mientras suena", "Show the lyrics as the song plays")),
            (1, self.t("Traducir", "Translate"), self.guardado.letra_traducida, self.t("Traducir la letra", "Translate the lyrics")),
            (2, "Romaji", self.guardado.letra_romaji, self.t("Escribir en nuestras letras lo que está en japonés", "Write Japanese lyrics in Latin letters")),
        ];
        for (i, s, si, ayuda) in opciones.into_iter().take(if puesta { 3 } else { 1 }) {
            let g = ui.painter().layout_no_wrap(s.to_owned(), l.letra(28.0), BLANCO);
            let ancho = g.size().x / l.esc + 34.0;
            let r = l.r(x - ancho, 746.0, x, 796.0);
            x -= ancho + 10.0;
            let b = ui.interact(r, ui.scope_id().with(("letra", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let base = if si { VERDE } else { Color32::from_rgb(226, 222, 224) };
            let fondo = if b.hovered() { mezclar(base, BLANCO, 0.25) } else { base };
            ui.painter().rect(r, l.radio(25.0), fondo, Stroke::new(1.5 * l.esc, mezclar(base, Color32::BLACK, 0.2)), StrokeKind::Inside);
            ui.painter().galley_with_override_text_color(r.center() - g.size() / 2.0, g, if si { BLANCO } else { MARRON });
            if b.on_hover_text(ayuda).clicked() {
                match i {
                    0 => self.guardado.letra ^= true,
                    1 => self.guardado.letra_traducida ^= true,
                    _ => self.guardado.letra_romaji ^= true,
                }
                self.letra.sin_traducir = None;
                self.cambiado();
            }
        }
        self.letra.botones = x;
    }

    pub(super) fn dibujar_letra(&mut self, ui: &mut Ui, l: &Lienzo) {
        let zona = l.r(284.0, 806.0, 1106.0, 1190.0);
        let ahora = self.tiempos().0;
        let idioma = self.idioma_de_traduccion();
        let nota = |ui: &mut Ui, s: &str| {
            let g = ui.painter().layout(s.to_owned(), l.letra(34.0), GRIS, zona.width() * 0.8);
            ui.painter().galley(pos2(zona.center().x - g.size().x / 2.0, zona.top() + 110.0 * l.esc), g, GRIS);
        };
        // A la izquierda de los botones, en los renglones que haga falta.
        let botones = self.letra.botones;
        let aviso = |ui: &Ui, s: &str| {
            let hacer = |talla: f32| ui.painter().layout(s.to_owned(), l.letra(talla), GRIS, (botones - 286.0) * l.esc);
            let g = [21.0, 19.0].into_iter().map(hacer).find(|g| g.size().y < 62.0 * l.esc).unwrap_or_else(|| hacer(17.0));
            ui.painter().galley(l.p(286.0, 771.0) - vec2(0.0, g.size().y / 2.0), g, GRIS);
        };
        let letra = match &self.letra.estado {
            Estado::Lista(x) => x,
            Estado::Buscando => {
                egui::Spinner::new().color(VERDE).paint_at(ui, Rect::from_center_size(zona.center() - vec2(0.0, 60.0 * l.esc), vec2(70.0, 70.0) * l.esc));
                return;
            }
            Estado::NoHay(s) => return nota(ui, &s.clone()),
            Estado::Nada => return nota(ui, self.t("Aquí sale la letra de lo que suene", "The lyrics of the current song appear here")),
        };
        if letra.con_tiempos && letra.de_la_completa && letra.anclas.is_empty() {
            aviso(ui, self.t("Letra de la versión completa: si no va con la canción, pulsa el verso que suena", "Lyrics from the full version: if they drift, click the line being sung"));
        } else if !letra.con_tiempos {
            aviso(ui, self.t("Letra sin tiempos: muévela con la rueda", "Untimed lyrics: use the wheel to scroll"));
        }

        let n = letra.versos.len();
        let verso = if letra.con_tiempos { letra.verso(ahora) } else { None };
        // Cada verso, con lo que lleve debajo, ocupa lo que ocupe.
        let traduccion = letra.traducciones.get(idioma).filter(|t| self.guardado.letra_traducida && t.len() == n);
        let bloque = |i: usize, fuerza: f32| {
            let texto = letra.texto(i);
            let mut j = LayoutJob { halign: Align::Center, wrap: egui::text::TextWrapping::wrap_at_width(zona.width()), ..Default::default() };
            let mut poner = |s: &str, talla: f32, color: Color32| {
                let s = if j.text.is_empty() { s.to_owned() } else { format!("\n{s}") };
                j.append(&s, 0.0, egui::TextFormat::simple(l.letra(talla), color));
            };
            let tinta = |c: Color32| mezclar(BLANCO, c, 0.55 + 0.45 * fuerza);
            if texto.is_empty() {
                poner("♪", 34.0, tinta(VERDE));
            } else {
                poner(&texto, 35.0 + 6.0 * fuerza, tinta(if fuerza > 0.5 { Color32::from_rgb(70, 150, 8) } else { MARRON }));
                if let Some(r) = letra.romaji.get(i).filter(|r| self.guardado.letra_romaji && !r.is_empty()) {
                    poner(r, 28.0, tinta(Color32::from_rgb(226, 78, 140)));
                }
                if let Some(t) = traduccion.map(|t| &t[i]).filter(|t| !t.is_empty()) {
                    poner(t, 27.0, tinta(Color32::from_rgb(92, 100, 128)));
                }
            }
            ui.painter().layout_job(j)
        };
        let p = ui.painter().with_clip_rect(zona);
        let mut pulsado = None;
        let mut va = self.letra.va;
        if letra.con_tiempos {
            // Se desliza hasta el que toca; de un salto si está lejos.
            let meta = verso.map_or(0.0, |v| v as f32);
            let dt = ui.input(|i| i.stable_dt).min(0.1);
            va = if (meta - va).abs() > 4.0 { meta } else { va + (meta - va) * (1.0 - (-9.0 * dt).exp()) };
            if (meta - va).abs() > 0.002 {
                ui.ctx().request_repaint();
            } else {
                va = meta;
            }
        } else if ui.rect_contains_pointer(zona) {
            va = (va - ui.input(|i| i.smooth_scroll_delta().y) * 0.02).clamp(0.0, n.saturating_sub(1) as f32);
        }
        let cerca = |i: usize| if letra.con_tiempos && verso.is_none() { 0.0 } else { (1.0 - (i as f32 - va).abs()).clamp(0.0, 1.0) };
        let hueco = 24.0 * l.esc;
        // El verso que se canta queda siempre a la misma altura; a su alrededor, los demás.
        let base = va.floor() as usize;
        let alto = |i: usize| bloque(i, cerca(i)).size().y + hueco;
        let arriba = zona.top() + if letra.con_tiempos { 70.0 } else { 20.0 } * l.esc - alto(base.min(n - 1)) * va.fract();
        let mut dibujar = |i: usize, y: f32, g: std::sync::Arc<egui::Galley>| {
            let r = Rect::from_min_size(pos2(zona.left(), y), vec2(zona.width(), g.size().y));
            // Se desvanecen en los bordes: por abajo está la chibi.
            let k = ((r.center().y - zona.top()) / (50.0 * l.esc)).min((zona.bottom() - r.center().y) / (55.0 * l.esc)).clamp(0.0, 1.0);
            let visible = r.intersect(zona);
            if letra.con_tiempos && visible.is_positive() && !letra.versos[i].texto.is_empty() {
                let b = ui.interact(visible, ui.scope_id().with(("verso", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                if b.hovered() {
                    p.rect_filled(r.expand2(vec2(0.0, 6.0 * l.esc)), l.radio(12.0), VERDE.gamma_multiply(0.12));
                }
                if b.on_hover_text(self.t("¿Va por aquí? Pulsa para cuadrar la letra", "Is this the current line? Click to sync the lyrics")).clicked() {
                    pulsado = Some(i);
                }
            }
            p.add(egui::epaint::TextShape::new(pos2(zona.center().x, y), g, MARRON).with_opacity_factor(k));
        };
        let mut y = arriba;
        for i in base..n {
            if y > zona.bottom() {
                break;
            }
            let g = bloque(i, cerca(i));
            let h = g.size().y;
            dibujar(i, y, g);
            y += h + hueco;
        }
        let mut y = arriba;
        for i in (0..base.min(n)).rev() {
            let g = bloque(i, cerca(i));
            y -= g.size().y + hueco;
            if y + g.size().y < zona.top() {
                break;
            }
            dibujar(i, y, g);
        }
        // Que el siguiente cambie a su hora aunque no se mueva nada más.
        if self.sonando() && let Some(f) = (verso.map_or(0, |v| v + 1) < n && letra.con_tiempos).then(|| letra.falta(verso.map_or(0, |v| v + 1), ahora)) {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f32((f - 0.15).clamp(0.016, 1.0)));
        }
        self.letra.va = va;
        if let Some(i) = pulsado
            && let Estado::Lista(x) = &mut self.letra.estado
        {
            x.cuadrar(i, ahora);
            self.guardar_letra();
        }
    }
}
