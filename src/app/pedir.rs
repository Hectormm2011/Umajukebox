//! La ventana de pedir canción, como la del juego: ficha arriba, carátulas y dos botones.

use super::{App, Panel, Pestana, pantalla::{BLANCO, GRIS}};
use crate::{
    cancion::{Cancion, Idioma, minutos},
    dibujo::{Forma, Lienzo, MARRON, VERDE, boton, mezclar, texto},
    locales,
};
use egui::{Align2, Color32, Key, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

const COLUMNAS: usize = 4;
const LINEA: Color32 = Color32::from_rgb(62, 128, 6);

/// Lo que se enseña arriba de la canción elegida.
struct Ficha {
    titulo: String,
    lineas: Vec<String>,
    descripcion: String,
    portada: Option<String>,
}

impl App {
    pub(super) fn ventana_pedir(&mut self, ui: &mut Ui, l: &Lienzo) {
        let r = l.r(192.0, 125.0, 1203.0, 1876.0);
        self.marco(ui, l, r, 91.0, self.t("Caja de música", "Jukebox"));
        self.ficha_elegida(ui, l);
        self.fuentes(ui, l);

        ui.painter().rect_filled(l.r(204.0, 736.0, 1191.0, 1690.0), l.radio(10.0), Color32::from_rgb(238, 238, 238));
        let dentro = l.r(226.0, 750.0, 1182.0, 1688.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(dentro), |ui| {
            Self::estilo(ui, l);
            ui.set_clip_rect(dentro.expand2(vec2(8.0 * l.esc, 0.0)));
            if self.pestana == Pestana::Spotify && !self.sp_conectado {
                self.spotify_sin_conectar(ui, l);
                return;
            }
            match self.pestana {
                Pestana::Juego => self.buscador(ui, l, self.t("Filtrar las canciones del juego", "Filter the game's songs")),
                Pestana::YouTube => self.buscador(ui, l, self.t("Canción, artista o enlace de YouTube", "Song, artist or YouTube link")),
                Pestana::Spotify => {
                    self.buscador(ui, l, self.t("Canción o artista en Spotify", "Song or artist on Spotify"));
                    self.listas_de_spotify(ui);
                }
                Pestana::Locales => {
                    self.buscador(ui, l, self.t("Filtrar por título, artista o álbum", "Filter by title, artist or album"));
                    self.botones_de_mi_pc(ui);
                }
                Pestana::Playlists => self.cabecera_playlists(ui, l),
                Pestana::Cola if !self.guardado.cola.is_empty() => {
                    if ui.button(self.t("Vaciar la cola", "Empty the queue")).clicked() {
                        self.guardado.cola.clear();
                        self.ya_contadas.clear();
                        self.cambiado();
                    }
                }
                Pestana::Cola => {}
            }
            self.rejilla(ui, l);
        });

        let (b, r) = boton(ui, l, "cancelar", l.r(270.0, 1728.0, 672.0, 1834.0), BLANCO, 18.0, Forma::Recta);
        texto(ui, r.center(), Align2::CENTER_CENTER, self.t("Cancelar", "Cancel"), l.letra(42.0), MARRON, r.width() * 0.9);
        if b.clicked() {
            self.panel = None;
        }
        let puede = self.cuantas() > 0 && self.elegida < self.cuantas();
        let (b, r) = boton(ui, l, "pedir-esta", l.r(723.0, 1728.0, 1125.0, 1834.0), if puede { VERDE } else { Color32::from_rgb(176, 178, 172) }, 18.0, Forma::Recta);
        let s = if self.pestana == Pestana::Cola { self.t("Poner ya", "Play Now") } else { self.t("Pedir canción", "Request Song") };
        texto(ui, r.center(), Align2::CENTER_CENTER, s, l.letra(42.0), BLANCO, r.width() * 0.92);
        if b.clicked() && puede {
            self.pedir_elegida(false);
        }
    }

    /// Lo de las playlists, con la música del ordenador que se ve ahora mismo.
    fn botones_de_mi_pc(&mut self, ui: &mut Ui) {
        if self.cuantas() == 0 {
            return;
        }
        let (mut como, mut hacer) = (None, false);
        ui.horizontal_wrapped(|ui| {
            como = self.botones_de_lista(ui);
            let b = ui.button(format!("+ {}", self.t("Playlist", "Playlist")));
            hacer = b.on_hover_text(self.t("Guardar estas canciones como playlist", "Save these songs as a playlist")).clicked();
        });
        if como.is_none() && !hacer {
            return;
        }
        let canciones: Vec<Cancion> = self.visibles().into_iter().filter_map(|i| self.cancion_en(i).cloned()).collect();
        if let Some(como) = como {
            self.poner_lista(canciones, como);
        } else if !canciones.is_empty() {
            let filtro = self.textos.get(&Pestana::Locales).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
            let carpeta = self.guardado.carpeta_musica.as_ref().and_then(|c| Some(c.file_name()?.to_string_lossy().into_owned()));
            let nombre = filtro.or(carpeta).unwrap_or_else(|| self.t("Mi playlist", "My playlist").into());
            self.guardar_playlist(crate::cancion::Playlist { nombre, canciones, ..Default::default() });
        }
    }

    // ---------------------------------------------------------------- qué hay en cada pestaña

    /// Las que se ven: posiciones dentro de la lista de la pestaña, ya filtradas.
    fn visibles(&self) -> Vec<usize> {
        let q = self.textos.get(&self.pestana).map(|s| s.trim().to_lowercase()).unwrap_or_default();
        let casa = |xs: &[&str]| q.is_empty() || xs.iter().any(|x| x.to_lowercase().contains(&q));
        match self.pestana {
            Pestana::Juego => (0..self.datos.canciones.len())
                .filter(|&i| {
                    let c = &self.datos.canciones[i];
                    casa(&[&c.titulo_en, &c.titulo_jp, &c.creditos_en, &c.creditos_jp])
                })
                .collect(),
            Pestana::Cola | Pestana::Playlists => (0..self.cuantas()).collect(),
            p => {
                let l = self.listas.get(&p).map_or(&[][..], |l| &l.canciones);
                (0..l.len()).filter(|&i| p != Pestana::Locales || casa(&[&l[i].titulo, &l[i].artista, &l[i].album])).collect()
            }
        }
    }

    pub(super) fn cuantas(&self) -> usize {
        match self.pestana {
            Pestana::Juego => self.datos.canciones.len(),
            Pestana::Cola => self.guardado.cola.len(),
            Pestana::Playlists => self.guardado.playlists.get(self.playlist).map_or(0, |p| p.canciones.len()),
            p => self.listas.get(&p).map_or(0, |l| l.canciones.len()),
        }
    }

    pub(super) fn cancion_en(&self, i: usize) -> Option<&Cancion> {
        match self.pestana {
            Pestana::Juego => None,
            Pestana::Cola => self.guardado.cola.get(i),
            Pestana::Playlists => self.guardado.playlists.get(self.playlist)?.canciones.get(i),
            p => self.listas.get(&p)?.canciones.get(i),
        }
    }

    fn ficha_de(&self, i: usize) -> Option<Ficha> {
        if self.pestana == Pestana::Juego {
            let c = self.datos.canciones.get(i)?;
            return Some(Ficha {
                titulo: self.del_juego(&c.titulo_en, &c.titulo_jp).into(),
                lineas: self.del_juego(&c.creditos_en, &c.creditos_jp).lines().map(str::to_owned).collect(),
                descripcion: self.del_juego(&c.descripcion_en, &c.descripcion_jp).into(),
                portada: Some(self.portada_juego(c.id)),
            });
        }
        let c = self.cancion_en(i)?;
        let mut lineas = vec![];
        for (n, v) in [(self.t("Artista", "Artist"), &c.artista), (self.t("Álbum", "Album"), &c.album)] {
            if !v.is_empty() {
                lineas.push(format!("{n}: {v}"));
            }
        }
        if c.duracion > 0.0 {
            lineas.push(format!("{}: {}", self.t("Duración", "Length"), minutos(c.duracion)));
        }
        let descripcion = match self.guardado.historial.iter().find(|a| a.cancion.fuente == c.fuente) {
            Some(a) => {
                let (n, likes) = (a.veces, self.likes_de(c));
                match self.guardado.idioma {
                    Idioma::Espanol => format!("Ha sonado {n} {} · ♥ {likes}", if n == 1 { "vez" } else { "veces" }),
                    Idioma::Ingles => format!("Played {n} {} · ♥ {likes}", if n == 1 { "time" } else { "times" }),
                    Idioma::Japones => format!("{n}回再生 · ♥ {likes}"),
                }
            }
            None => self.t("Todavía no ha sonado en tu caja de música.", "It hasn't played on your jukebox yet.").into(),
        };
        Some(Ficha { titulo: c.titulo.clone(), lineas, descripcion, portada: c.portada.clone() })
    }

    pub(super) fn portada_juego(&self, id: u32) -> String {
        format!("juego:{}/{id}", self.guardado.juego)
    }

    /// Pide la elegida: a la cola o, si no suena nada o `ya`, al momento.
    pub(super) fn pedir_elegida(&mut self, ya: bool) {
        let i = self.elegida;
        match self.pestana {
            Pestana::Juego => self.pedir_del_juego(i, ya),
            Pestana::Cola if i < self.guardado.cola.len() => {
                let c = self.guardado.cola.remove(i);
                self.cambiado();
                self.pedir(c, true);
            }
            _ => {
                if let Some(c) = self.cancion_en(i).cloned() {
                    self.pedir(c, ya);
                }
            }
        }
    }

    fn pedir_del_juego(&mut self, i: usize, ya: bool) {
        if let Some(c) = self.cancion_del_juego(i) {
            self.pedir(c, ya);
        }
    }

    pub(super) fn cancion_del_juego(&mut self, i: usize) -> Option<Cancion> {
        let c = self.datos.canciones.get(i)?;
        // Así se llaman en el historial y en las listas, aunque el archivo no exista: suenan del juego.
        let ruta = self.base.join("modelos/musica").join(format!("{}.ogg", c.id));
        let del_juego = self.audio_del_juego(&ruta);
        if !ruta.exists() && del_juego.is_none() {
            let s = if crate::preparar::extractor(&self.base).is_some() {
                self.t("Tu juego aún no había descargado esa canción. Cuando la tenga: Menú → Buscar novedades en el juego", "Your game hadn't downloaded that song yet. Once it has: Menu → Look for new content")
            } else {
                self.t("Falta el audio de esa canción: LEEME.md dice cómo sacarlo del juego", "That song's audio is missing: LEEME.md explains how to extract it")
            };
            self.avisar(s);
            return None;
        }
        let mut leida = locales::leer(&ruta);
        if let Some(d) = del_juego.and_then(|r| crate::hca::duracion(&r).ok()) {
            leida.duracion = d;
        }
        Some(Cancion {
            titulo: self.del_juego(&c.titulo_en, &c.titulo_jp).into(),
            album: "Umamusume: Pretty Derby".into(),
            portada: Some(self.portada_juego(c.id)),
            ..leida
        })
    }

    // ---------------------------------------------------------------- dibujo

    fn ficha_elegida(&mut self, ui: &mut Ui, l: &Lienzo) {
        let zona = l.r(192.0, 216.0, 1203.0, 576.0);
        let p = ui.painter().with_clip_rect(zona.intersect(ui.clip_rect()));
        // Azul noche con luces desenfocadas que suben despacio, como en el juego.
        let mut m = egui::Mesh::default();
        for (q, c) in [(zona.left_top(), 0), (zona.right_top(), 0), (zona.right_bottom(), 1), (zona.left_bottom(), 1)] {
            m.colored_vertex(q, [Color32::from_rgb(20, 44, 82), Color32::from_rgb(12, 26, 56)][c]);
        }
        m.add_triangle(0, 1, 2);
        m.add_triangle(0, 2, 3);
        p.add(Shape::mesh(m));
        let t = (self.ahora() % 1000.0) as f32;
        for i in 0..11 {
            let k = i as f32;
            let x = 215.0 + (k * 173.0 + 40.0) % 970.0;
            let alto = 60.0 + (k * 37.0) % 70.0;
            let y = 600.0 - (k * 97.0 + t * (7.0 + k % 4.0)) % 420.0;
            for f in 0..5 {
                let g = 1.0 - f as f32 * 0.17;
                p.add(egui::epaint::EllipseShape::filled(l.p(x, y), vec2(34.0, alto) * g * l.esc, Color32::from_rgba_unmultiplied(70, 150, 190, 9)));
            }
        }

        let Some(f) = self.ficha_de(self.elegida) else {
            let s = match self.pestana {
                Pestana::Cola => self.t("La cola está vacía", "The queue is empty"),
                Pestana::Playlists => self.t("Playlists", "Playlists"),
                Pestana::Locales => self.t("Elige tu carpeta de música", "Choose your music folder"),
                Pestana::Spotify if !self.sp_conectado => self.t("Conecta tu Spotify", "Connect your Spotify"),
                _ => self.t("Busca una canción", "Search for a song"),
            };
            texto(ui, zona.center(), Align2::CENTER_CENTER, s, l.letra(44.0), BLANCO, zona.width() * 0.9);
            return;
        };
        let foto = l.r(238.0, 239.0, 410.0, 411.0);
        let tex = self.imagenes.ver(f.portada.as_deref(), true);
        self.caratula(ui, l, foto, tex.as_ref(), Some(&f.titulo), 0.0);
        texto(ui, l.p(435.0, 262.0), Align2::LEFT_CENTER, &f.titulo, l.letra(38.0), BLANCO, 640.0 * l.esc);
        ui.painter().line_segment([l.p(435.0, 287.0), l.p(1077.0, 287.0)], Stroke::new((2.0 * l.esc).max(1.0), Color32::from_white_alpha(190)));
        let alto = if f.lineas.len() > 3 { 29.0 } else { 34.0 };
        for (i, s) in f.lineas.iter().take(4).enumerate() {
            texto(ui, l.p(435.0, 310.0 + i as f32 * alto), Align2::LEFT_CENTER, s, l.letra(alto * 0.85), BLANCO, 640.0 * l.esc);
        }
        // La descripción se encoge hasta que cabe.
        let caja = l.r(238.0, 436.0, 1157.0, 566.0);
        let mut talla = 32.0;
        loop {
            let g = ui.painter().layout(f.descripcion.clone(), l.letra(talla), BLANCO, caja.width());
            if g.size().y <= caja.height() || talla < 18.0 {
                ui.painter().with_clip_rect(caja).galley(caja.min, g, BLANCO);
                break;
            }
            talla -= 1.0;
        }

        // El botón redondo la pone al momento.
        let (c, radio) = (l.p(1138.0, 330.0), 43.0 * l.esc);
        let b = ui.interact(Rect::from_center_size(c, vec2(2.0, 2.0) * radio), ui.scope_id().with("poner-ya"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let verde = if b.hovered() { mezclar(VERDE, BLANCO, 0.2) } else { VERDE };
        let p = ui.painter();
        p.circle_filled(c + vec2(0.0, 5.0 * l.esc), radio, LINEA);
        p.circle(c, radio, verde, Stroke::new(3.0 * l.esc, LINEA));
        let q = |x: f32, y: f32| c + vec2(x, y) * l.esc;
        p.add(Shape::convex_polygon(vec![q(-11.0, -18.0), q(20.0, 0.0), q(-11.0, 18.0)], BLANCO, Stroke::new(2.0 * l.esc, BLANCO)));
        if b.on_hover_text(self.t("Ponerla ya", "Play it now")).clicked() {
            self.pedir_elegida(true);
        }
        self.boton_a_playlist(ui, l);
    }

    /// La banda verde y los botones redondos, para escoger de dónde sale la música.
    fn fuentes(&mut self, ui: &mut Ui, l: &Lienzo) {
        let banda = l.r(226.0, 588.0, 1169.0, 624.0);
        let p = ui.painter();
        let corte = banda.height() * 0.45;
        let forma = |x0: f32, x1: f32, c0: f32| {
            vec![pos2(x0 + c0, banda.top()), pos2(x1 + corte, banda.top()), pos2(x1, banda.bottom()), pos2(x0, banda.bottom())]
        };
        let fin = banda.right() - 44.0 * l.esc;
        p.add(Shape::convex_polygon(forma(banda.left(), fin, 0.0), VERDE, Stroke::NONE));
        for k in [10.0, 25.0] {
            p.add(Shape::convex_polygon(forma(fin + k * l.esc, fin + (k + 7.0) * l.esc, corte), VERDE, Stroke::NONE));
        }
        p.text(pos2(banda.left() + 14.0 * l.esc, banda.center().y), Align2::LEFT_CENTER, self.t("¿De dónde sale la música?", "Music source"), l.letra(27.0), BLANCO);

        let mut nombres = vec![];
        if !self.datos.canciones.is_empty() {
            nombres.push((Pestana::Juego, self.t("Del juego", "Game").to_owned()));
        }
        nombres.extend([
            (Pestana::YouTube, "YT Music".to_owned()),
            (Pestana::Spotify, "Spotify".to_owned()),
            (Pestana::Locales, self.t("Mi PC", "My PC").to_owned()),
            (Pestana::Playlists, self.t("Playlists", "Playlists").to_owned()),
            (Pestana::Cola, format!("{} ({})", self.t("Cola", "Queue"), self.guardado.cola.len())),
        ]);
        // En dos filas de tres: en una no caben con aire.
        let letra = l.letra(31.0);
        let ancho = banda.width() / 3.0;
        for (i, (pestana, n)) in nombres.into_iter().enumerate() {
            let (x, y) = (banda.left() + (i % 3) as f32 * ancho + 24.0 * l.esc, l.p(0.0, 654.0 + (i / 3) as f32 * 52.0).y);
            let r = Rect::from_min_max(pos2(x, y - 25.0 * l.esc), pos2(x + ancho - 30.0 * l.esc, y + 25.0 * l.esc));
            let b = ui.interact(r, ui.scope_id().with(("fuente", pestana)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let esta = self.pestana == pestana;
            let c = pos2(x + 22.0 * l.esc, y);
            let p = ui.painter();
            p.circle_filled(c + vec2(0.0, 3.0 * l.esc), 21.0 * l.esc, Color32::from_rgb(150, 150, 158));
            p.circle(c, 21.0 * l.esc, BLANCO, Stroke::new(2.0 * l.esc, Color32::from_rgb(150, 150, 158)));
            let relleno = if esta { VERDE } else if b.hovered() { Color32::from_rgb(196, 226, 150) } else { Color32::from_rgb(214, 214, 216) };
            p.circle(c, 13.5 * l.esc, relleno, Stroke::new(2.0 * l.esc, if esta { LINEA } else { Color32::from_rgb(178, 178, 184) }));
            p.text(pos2(c.x + 32.0 * l.esc, y), Align2::LEFT_CENTER, n, letra.clone(), MARRON);
            if b.clicked() && !esta {
                self.cambiar_pestana(pestana);
            }
        }
    }

    pub(super) fn cambiar_pestana(&mut self, p: Pestana) {
        self.pestana = p;
        self.elegida = self.visibles().first().copied().unwrap_or(0);
        self.enfocar = matches!(p, Pestana::YouTube | Pestana::Spotify);
    }

    fn buscador(&mut self, ui: &mut Ui, l: &Lienzo, pista: &str) {
        let p = self.pestana;
        let mut s = self.textos.get(&p).cloned().unwrap_or_default();
        let antes = s.clone();
        let mut ir = false;
        ui.horizontal(|ui| {
            let en_boton = match p {
                Pestana::Juego => None,
                Pestana::Locales => Some(self.t("Carpeta…", "Folder…")),
                _ => Some(self.t("Buscar", "Search")),
            };
            // Lo que pida el botón, que en cada idioma mide una cosa.
            let del_boton = en_boton.map(|b| (ui.painter().layout_no_wrap(b.to_owned(), l.letra(34.0), BLANCO).size().x + 52.0 * l.esc).max(202.0 * l.esc) + 24.0 * l.esc);
            let ancho = ui.available_width() - del_boton.unwrap_or(8.0 * l.esc);
            let caja = egui::TextEdit::singleline(&mut s).hint_text(egui::RichText::new(pista).color(Color32::from_rgb(178, 168, 164))).desired_width(ancho).margin(vec2(18.0, 12.0) * l.esc);
            let r = ui.add(caja);
            if std::mem::take(&mut self.enfocar) {
                r.request_focus();
            }
            ir = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if let Some(b) = en_boton {
                let b = egui::Button::new(egui::RichText::new(b).color(BLANCO)).fill(VERDE);
                let pulsado = ui.add_sized(vec2(ui.available_width() - 8.0 * l.esc, r.rect.height()), b).clicked();
                if pulsado && p == Pestana::Locales {
                    self.aparte(|| rfd::FileDialog::new().pick_folder(), |a, d| if let Some(d) = d { a.leer_carpeta(d) });
                } else {
                    ir |= pulsado;
                }
            }
        });
        let cambia = s != antes;
        self.textos.insert(p, s);
        if cambia && matches!(p, Pestana::Juego | Pestana::Locales) {
            // Lo elegido es siempre algo que se ve.
            let v = self.visibles();
            if !v.contains(&self.elegida) {
                self.elegida = v.first().copied().unwrap_or(0);
            }
        }
        if ir {
            self.buscar();
        }
    }

    fn rejilla(&mut self, ui: &mut Ui, l: &Lienzo) {
        if let Some(li) = self.listas.get(&self.pestana) {
            if li.buscando {
                ui.horizontal(|ui| {
                    ui.spinner();
                    if !li.canciones.is_empty() {
                        ui.label(li.canciones.len().to_string());
                    }
                });
            }
            if let Some(e) = &li.error {
                ui.label(e);
            }
        }
        let v = self.visibles();
        if v.is_empty() {
            let s = match self.pestana {
                Pestana::Cola => self.t("Lo que pidas mientras suena otra canción espera aquí.", "Songs you request while another one plays will wait here."),
                Pestana::Locales if self.guardado.carpeta_musica.is_none() => self.t("Elige la carpeta donde guardas tu música, o arrastra canciones a la ventana.", "Choose your music folder, or drop songs on the window."),
                Pestana::Juego => self.t("Ninguna se llama así.", "No song matches."),
                Pestana::Playlists if self.trayendo => return,
                Pestana::Playlists if self.guardado.playlists.is_empty() => self.t(
                    "Pega el enlace de una playlist de YouTube Music o Spotify, o escribe un nombre para hacer la tuya.",
                    "Paste a YouTube Music or Spotify playlist link, or type a name to create your own.",
                ),
                Pestana::Playlists => self.t(
                    "Esta playlist está vacía. Añade archivos de tu PC, o elige una canción en otra pestaña y pulsa «+».",
                    "This playlist is empty. Add files from your PC, or choose a song in another tab and press “+”.",
                ),
                _ => return,
            };
            ui.label(s);
            return;
        }
        // Las del juego se reconocen por la carátula; las demás llevan el nombre debajo.
        let con_nombre = self.pestana != Pestana::Juego;
        let (lado, hueco) = (218.0 * l.esc, 23.0 * l.esc);
        let alto = lado + if con_nombre { 72.0 * l.esc } else { 0.0 };
        let doble = ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary));
        let (mut pedir, mut quitar) = (false, None);
        // Cada fila deja sitio encima para las esquinas verdes, que si no se cortarían en la primera.
        let aire = 13.0 * l.esc;
        ui.spacing_mut().item_spacing.y = hueco - aire;
        egui::ScrollArea::vertical().id_salt(("rejilla", self.pestana)).auto_shrink(false).show_rows(ui, alto + aire, v.len().div_ceil(COLUMNAS), |ui, filas| {
            for f in filas {
                let (fila, _) = ui.allocate_exact_size(vec2(ui.available_width(), alto + aire), Sense::hover());
                for (k, &i) in v[f * COLUMNAS..].iter().take(COLUMNAS).enumerate() {
                    let r = Rect::from_min_size(fila.min + vec2(k as f32 * (lado + hueco) + 10.0 * l.esc, aire), vec2(lado, lado));
                    let b = ui.interact(r.with_max_y(r.top() + alto), ui.scope_id().with(("casilla", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let (titulo, artista, portada) = match self.cancion_en(i) {
                        Some(c) => (c.titulo.clone(), c.artista.clone(), c.portada.clone()),
                        None => {
                            let c = &self.datos.canciones[i];
                            (self.del_juego(&c.titulo_en, &c.titulo_jp).to_owned(), String::new(), Some(self.portada_juego(c.id)))
                        }
                    };
                    let tex = self.imagenes.ver(portada.as_deref(), false);
                    self.caratula(ui, l, r, tex.as_ref(), Some(&titulo), 0.0);
                    if b.hovered() {
                        ui.painter().rect_filled(r, 0.0, Color32::from_white_alpha(26));
                    }
                    if con_nombre {
                        texto(ui, pos2(r.left(), r.bottom() + 27.0 * l.esc), Align2::LEFT_CENTER, &titulo, l.letra(26.0), MARRON, lado);
                        texto(ui, pos2(r.left(), r.bottom() + 57.0 * l.esc), Align2::LEFT_CENTER, &artista, l.letra(21.0), GRIS, lado);
                    }
                    if i == self.elegida {
                        self.esquinas(ui, l, r);
                    }
                    if matches!(self.pestana, Pestana::Cola | Pestana::Playlists) {
                        let c = r.right_top() + vec2(-24.0, 24.0) * l.esc;
                        let x = ui.interact(Rect::from_center_size(c, vec2(46.0, 46.0) * l.esc), ui.scope_id().with(("quitar", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        ui.painter().circle(c, 21.0 * l.esc, Color32::from_rgb(240, 60, 70), Stroke::new(3.0 * l.esc, BLANCO));
                        for s in [1.0, -1.0] {
                            ui.painter().line_segment([c + vec2(-8.0, -8.0 * s) * l.esc, c + vec2(8.0, 8.0 * s) * l.esc], Stroke::new(4.0 * l.esc, BLANCO));
                        }
                        let s = if self.pestana == Pestana::Cola { self.t("Quitar de la cola", "Remove from queue") } else { self.t("Quitar de la playlist", "Remove from playlist") };
                        if x.on_hover_text(s).clicked() {
                            quitar = Some(i);
                        }
                    }
                    if b.clicked() {
                        self.elegida = i;
                        pedir = doble;
                    }
                    if !con_nombre {
                        b.on_hover_text(titulo);
                    }
                }
            }
        });
        if let Some(i) = quitar {
            if self.pestana == Pestana::Cola {
                self.guardado.cola.remove(i);
            } else if let Some(p) = self.guardado.playlists.get_mut(self.playlist) {
                p.canciones.remove(i);
            }
            self.elegida = self.elegida.min(self.cuantas().saturating_sub(1));
            self.cambiado();
        } else if pedir {
            self.pedir_elegida(false);
        }
    }

    /// Las cuatro esquinas verdes de la carátula elegida.
    fn esquinas(&self, ui: &Ui, l: &Lienzo, r: Rect) {
        let late = ((self.ahora() * 4.0).sin() as f32 + 1.0) * 1.5;
        let r = r.expand(late * l.esc);
        let largo = 40.0 * l.esc;
        for (grosor, color) in [(17.0, LINEA), (11.0, Color32::from_rgb(142, 220, 34))] {
            let s = Stroke::new(grosor * l.esc, color);
            for (c, x, y) in [(r.left_top(), 1.0, 1.0), (r.right_top(), -1.0, 1.0), (r.right_bottom(), -1.0, -1.0), (r.left_bottom(), 1.0, -1.0)] {
                let (a, b) = (c + vec2(x * largo, 0.0), c + vec2(0.0, y * largo));
                ui.painter().add(Shape::line(vec![a, c, b], s));
                for q in [a, b, c] {
                    ui.painter().circle_filled(q, s.width / 2.0, color);
                }
            }
        }
    }

    /// Marco blanco con la cabecera verde de las ventanas del juego.
    pub(super) fn marco(&self, ui: &Ui, l: &Lienzo, r: Rect, cabecera: f32, titulo: &str) {
        let p = ui.painter();
        p.add(egui::epaint::Shadow { offset: [0, 2], blur: (26.0 * l.esc) as u8, spread: 0, color: Color32::from_black_alpha(90) }.as_shape(r, l.radio(18.0)));
        p.rect_filled(r, l.radio(18.0), Color32::from_rgb(250, 250, 250));
        let banda = r.with_max_y(r.top() + cabecera * l.esc);
        let radio = l.radio(18.0).nw;
        p.rect_filled(banda, egui::CornerRadius { nw: radio, ne: radio, sw: 0, se: 0 }, VERDE);
        p.rect_filled(banda.with_min_y(banda.bottom() - 6.0 * l.esc), 0.0, mezclar(VERDE, Color32::BLACK, 0.10));
        // Rejilla de rombos que se va perdiendo hacia la derecha.
        let q = p.with_clip_rect(banda.shrink(1.0));
        let paso = 24.0 * l.esc;
        for i in 0..15 {
            let x = banda.left() + (i as f32 - 2.0) * paso;
            let fuerza = (1.0 - i as f32 / 14.0) * 60.0;
            let s = Stroke::new(5.0 * l.esc, Color32::from_rgba_unmultiplied(48, 120, 0, fuerza as u8));
            q.line_segment([pos2(x, banda.top()), pos2(x + banda.height(), banda.bottom())], s);
            q.line_segment([pos2(x + banda.height(), banda.top()), pos2(x, banda.bottom())], s);
        }
        p.text(banda.center(), Align2::CENTER_CENTER, titulo, l.letra(44.0), BLANCO);
        p.rect_stroke(r, l.radio(18.0), Stroke::new((1.5 * l.esc).max(0.5), Color32::from_rgb(196, 196, 196)), StrokeKind::Outside);
    }

    /// La primera vez que se abre, con la lista del juego a la vista, como en el original.
    pub(super) fn abrir_pedir(&mut self) {
        self.panel = Some(Panel::Pedir);
        if self.cuantas() == 0 || self.elegida >= self.cuantas() {
            self.elegida = 0;
        }
        self.enfocar = matches!(self.pestana, Pestana::YouTube | Pestana::Spotify);
    }
}
