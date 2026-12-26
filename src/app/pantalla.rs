//! Lo que se ve. Todas las medidas son píxeles de la foto original (1390 × 2000).

use super::{App, Escena, Fase, Fuente, Panel, Particula, Pestana, color, leer_datos, medios::Mando, spotify};
use crate::{
    abrir_web,
    cancion::{Cancion, Idioma, minutos},
    dibujo::{Forma, Lienzo, MARRON, ROSA, VERDE, boton, boton_umazing, interruptor, mezclar, placa, texto, texto_con_borde},
    letrero::ALTO,
    motor::Ambiente,
    reproductor::Orden,
};
use eframe::egui_glow;
use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use egui::{Align2, Color32, Key, Rect, Sense, Shape, Stroke, StrokeKind, Ui, epaint::PaintCallback, pos2, vec2};
use std::sync::Arc;

pub(super) const BLANCO: Color32 = Color32::WHITE;
pub(super) const GRIS: Color32 = Color32::from_rgb(130, 118, 112);
const NARANJA: Color32 = Color32::from_rgb(255, 128, 20);
const AZUL: Color32 = Color32::from_rgb(64, 172, 255);

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let t = std::time::Instant::now();
        if !self.guion.is_empty() {
            if let Some(a) = self.medida.ultimo.replace(t) {
                self.medida.entre.push((t - a).as_secs_f32() * 1000.0);
            }
            self.medida.partes[2].push(std::mem::take(&mut self.escena.lock().unwrap().tardado));
        }
        self.atender();
        self.atender_letra();
        self.mirar_version();
        self.bailar();
        self.guion();
        // Con música va fluido; en reposo basta con menos y gasta menos batería.
        let meta = if self.sonando() { 1.0 } else { 0.0 };
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        self.encendido += (meta - self.encendido) * (dt * 3.0).min(1.0);
        let se_mueve = self.sonando() || self.panel.is_some() || !self.particulas.is_empty() || (self.encendido - meta).abs() > 0.01;
        // Con movimiento, el ritmo lo marca la pantalla: ver motor::ajustar_ritmo.
        let espera = if ctx.input(|i| i.viewport().minimized == Some(true)) {
            250
        } else if se_mueve {
            0
        } else {
            33
        };
        ctx.request_repaint_after(std::time::Duration::from_millis(espera));
        let titulo = match self.a_la_vista() {
            Some(c) if c.artista.is_empty() => c.titulo,
            Some(c) => format!("{} — {}", c.titulo, c.artista),
            None => "UMAJUKEBOX ♪ ♫".into(),
        };
        if titulo != self.rotulo {
            let (ancho, rgba) = self.rotulista.pintar(&titulo);
            self.escena.lock().unwrap().letrero_nuevo = Some((ancho, rgba));
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(if self.a_la_vista().is_some() { format!("{titulo} · Umajukebox") } else { "Umajukebox".into() }));
            self.rotulo = titulo;
        }
        if !self.guion.is_empty() { self.medida.partes[0].push(t.elapsed().as_secs_f32() * 1000.0); }
    }

    fn ui(&mut self, ui: &mut Ui, marco: &mut eframe::Frame) {
        if self.ventana == 0
            && let Ok(RawWindowHandle::Win32(h)) = marco.window_handle().map(|h| h.as_raw())
        {
            self.ventana = h.hwnd.get();
        }
        let t = std::time::Instant::now();
        let zona = ui.max_rect();
        let l = Lienzo::nuevo(zona);
        if !ui.ctx().egui_wants_keyboard_input() {
            if ui.input(|i| i.key_pressed(Key::Space)) {
                self.pausar();
            }
            if ui.input(|i| i.key_pressed(Key::F11)) {
                self.pantalla_completa();
            }
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.panel = None;
        }
        self.fondo(ui, zona, &l);
        ui.add_enabled_ui(self.panel.is_none(), |ui| {
            ui.style_mut().visuals.disabled_alpha = 1.0;
            self.marcadores(ui, &l);
            self.tarjeta(ui, &l);
            self.botones(ui, &l);
        });
        if let Some(p) = self.panel {
            self.ventana(ui, zona, &l, p);
        }
        self.mensaje(ui, &l);
        if !self.guion.is_empty() { self.medida.partes[1].push(t.elapsed().as_secs_f32() * 1000.0); }
    }

    fn raw_input_hook(&mut self, _: &egui::Context, entrada: &mut egui::RawInput) {
        entrada.events.extend(self.toques.pop_front());
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.13, 0.08, 0.07, 1.0]
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn on_exit(&mut self, _: Option<&glow::Context>) {
        self.guardar();
        self.callar();
        self.yt = None;
    }
}

/// Una opción de los paneles de bailes y trajes.
fn casilla(ui: &mut Ui, l: &Lienzo, r: Rect, esta: bool, s: &str) -> bool {
    let resp = ui.interact(r, ui.scope_id().with(s), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let fondo = if esta { mezclar(VERDE, BLANCO, 0.45) } else if resp.hovered() { mezclar(VERDE, BLANCO, 0.8) } else { BLANCO };
    ui.painter().rect(r, l.radio(14.0), fondo, Stroke::new(2.0 * l.esc, Color32::from_rgb(214, 204, 198)), StrokeKind::Inside);
    texto(ui, r.center(), Align2::CENTER_CENTER, s, l.letra(34.0), MARRON, r.width() * 0.92);
    resp.clicked()
}

/// 950 · 9.500 · 87,3 mil · 1,2 M
fn cantidad(n: u64, idioma: Idioma) -> String {
    let (punto, coma, mil) = match idioma {
        Idioma::Espanol => ('.', ',', " mil"),
        Idioma::Ingles => (',', '.', "K"),
        Idioma::Japones if n >= 10_000 => return format!("{}.{}万", n / 10_000, n / 1000 % 10),
        Idioma::Japones => (',', '.', ""),
    };
    match n {
        0..1000 => n.to_string(),
        1000..10_000 => format!("{}{punto}{:03}", n / 1000, n % 1000),
        10_000..1_000_000 => format!("{}{coma}{}{mil}", n / 1000, n / 100 % 10),
        _ => format!("{}{coma}{} M", n / 1_000_000, n / 100_000 % 10),
    }
}

impl App {
    fn pantalla_completa(&self) {
        let si = self.ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!si));
    }

    fn ambiente(&mut self) -> Ambiente {
        let portada = self.a_la_vista().and_then(|c| c.portada);
        Ambiente {
            tiempo: (self.ahora() % 3600.0) as f32,
            encendido: self.encendido,
            color_luz: self.color_luz,
            portada: self.imagenes.ver(portada.as_deref(), true).map(|t| t.id()),
        }
    }

    fn en_3d(&self, ui: &Ui, zona: Rect, dibujar: impl Fn(&Escena, &egui_glow::Painter) + Send + Sync + 'static) {
        let escena = self.escena.clone();
        ui.painter().add(PaintCallback {
            rect: zona,
            callback: Arc::new(egui_glow::CallbackFn::new(move |_, painter| {
                let t = std::time::Instant::now();
                let mut e = escena.lock().unwrap();
                let gl = painter.gl();
                if let Some((ancho, rgba)) = e.letrero_nuevo.take() {
                    e.motor.poner_letrero(gl, ancho, ALTO as u32, &rgba);
                }
                if let Some(m) = e.chibi_nuevo.take() {
                    e.motor.poner_chibi(gl, m);
                }
                if let Err(x) = e.motor.avanzar(gl) {
                    eprintln!("chibi: {x:#}");
                }
                dibujar(&e, painter);
                e.tardado += t.elapsed().as_secs_f32() * 1000.0;
            })),
        });
    }

    fn fondo(&mut self, ui: &mut Ui, zona: Rect, l: &Lienzo) {
        // Pared detrás de la caja, por si la ventana es más ancha que la foto.
        let mut m = egui::Mesh::default();
        for (p, c) in [(zona.left_top(), 0), (zona.right_top(), 0), (zona.right_bottom(), 1), (zona.left_bottom(), 1)] {
            m.colored_vertex(p, [Color32::from_rgb(74, 48, 44), Color32::from_rgb(30, 18, 18)][c]);
        }
        m.add_triangle(0, 1, 2);
        m.add_triangle(0, 2, 3);
        ui.painter().add(Shape::mesh(m));
        if let Some(t) = &self.pared {
            // Llena todo el hueco sin deformarse: lo que sobra se recorta por igual de los dos lados.
            let [ancho, alto] = t.resolution().map(|n| n as f32);
            let k = (zona.width() / ancho).max(zona.height() / alto);
            let trozo = vec2(zona.width() / (ancho * k), zona.height() / (alto * k));
            ui.painter().image(t.id(), zona, Rect::from_center_size(pos2(0.5, 0.5), trozo), BLANCO);
        }
        let a = self.ambiente();
        let (aspecto, alto) = (zona.width() / zona.height(), zona.height() / l.esc);
        self.en_3d(ui, zona, move |e, p| e.motor.fondo(p.gl(), aspecto, alto, &a));
        // Pantallita verde del selector: el tiempo que lleva.
        if self.a_la_vista().is_some() && self.encendido > 0.2 {
            let t = if self.cargando { "- - -".into() } else { minutos(self.tiempos().0) };
            ui.painter().text(l.p(696.0, 332.0), Align2::CENTER_CENTER, t, l.letra(36.0), Color32::from_rgb(8, 62, 26));
        }
    }

    pub(super) fn tiempos(&self) -> (f32, f32) {
        match (&self.actual, self.en_externo()) {
            (None, Some(e)) => (e.segundo, e.duracion),
            (Some(_), _) => (self.segundo, self.duracion),
            _ => (0.0, 0.0),
        }
    }

    /// Los marcadores de arriba: tiempo (TP), volumen (RP), canciones y pulgares.
    fn marcadores(&mut self, ui: &mut Ui, l: &Lienzo) {
        let (seg, dur) = self.tiempos();
        let g = 4.0 * l.esc;
        placa(ui, l, 60.0, 34.0, 660.0, 90.0);
        texto_con_borde(ui, l.p(84.0, 48.0), Align2::LEFT_CENTER, self.t("TIEMPO", "TIME"), l.letra(42.0), NARANJA, BLANCO, g);
        let resta = if dur > 0.0 { format!("{} / {}", minutos(seg), minutos(dur)) } else { minutos(seg) };
        texto_con_borde(ui, l.p(648.0, 46.0), Align2::RIGHT_CENTER, &resta, l.letra(36.0), NARANJA, BLANCO, g);
        let barra = l.r(84.0, 68.0, 650.0, 86.0);
        ui.painter().rect_filled(barra, l.radio(9.0), Color32::from_rgb(84, 76, 84));
        let k = if dur > 0.0 { (seg / dur).clamp(0.0, 1.0) } else { 0.0 };
        if k > 0.0 {
            let mut r = barra;
            r.set_width((barra.width() * k).max(barra.height()));
            ui.painter().rect_filled(r, l.radio(9.0), NARANJA);
            ui.painter().rect_filled(r.with_max_y(r.center().y), l.radio(9.0), Color32::from_rgb(255, 176, 72));
        }
        let r = ui.interact(barra.expand(8.0 * l.esc), ui.scope_id().with("tiempo"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if let Some(p) = r.interact_pointer_pos().filter(|_| r.clicked() && dur > 0.0) {
            self.ir(dur * ((p.x - barra.left()) / barra.width()).clamp(0.0, 1.0));
        }

        placa(ui, l, 700.0, 34.0, 1060.0, 90.0);
        texto_con_borde(ui, l.p(722.0, 48.0), Align2::LEFT_CENTER, "VOL", l.letra(42.0), AZUL, BLANCO, g);
        let v = self.guardado.volumen;
        texto_con_borde(ui, l.p(1048.0, 46.0), Align2::RIGHT_CENTER, &format!("{:.0}%", v * 100.0), l.letra(34.0), AZUL, BLANCO, g);
        for i in 0..10 {
            let x = 724.0 + i as f32 * 33.0;
            let r = l.r(x, 68.0, x + 29.0, 86.0);
            let lleno = v * 10.0 > i as f32 + 0.05;
            ui.painter().rect(r, l.radio(8.0), if lleno { AZUL } else { Color32::from_rgb(84, 76, 84) }, Stroke::new(1.0, Color32::from_rgb(34, 92, 150)), StrokeKind::Inside);
        }
        let zona = l.r(720.0, 58.0, 1056.0, 96.0);
        let r = ui.interact(zona, ui.scope_id().with("volumen"), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged() || r.clicked()) {
            let nuevo = (((p.x - zona.left()) / zona.width()) * 20.0).round() / 20.0;
            if (nuevo - v).abs() > 0.001 {
                self.volumen(nuevo);
            }
        }
        let rueda = if r.hovered() { ui.input(|i| i.smooth_scroll_delta().y) } else { 0.0 };
        if rueda != 0.0 {
            self.volumen(v + rueda * 0.002);
        }

        let (b, r) = boton(ui, l, "menu", l.r(1100.0, 28.0, 1240.0, 102.0), Color32::from_rgb(92, 160, 22), 16.0, Forma::Recta);
        let s = self.t("Menú", "Menu");
        let natural = ui.painter().layout_no_wrap(s.to_owned(), l.letra(38.0), BLANCO).size().x / l.esc;
        ui.painter().text(r.center(), Align2::CENTER_CENTER, s, l.letra(38.0 * (112.0 / natural).min(1.0)), BLANCO);
        if b.clicked() {
            self.panel = Some(Panel::Menu);
        }
    }

    fn tarjeta(&mut self, ui: &mut Ui, l: &Lienzo) {
        let p = ui.painter().clone();
        let vista = self.a_la_vista();
        let marco = l.r(270.0, 684.0, 1120.0, 1533.0);
        p.rect_filled(marco, l.radio(14.0), Color32::BLACK);
        p.rect_filled(l.r(270.0, 720.0, 1120.0, 1421.0), 0.0, BLANCO);
        let arriba = egui::CornerRadius { nw: l.radio(14.0).nw, ne: l.radio(14.0).ne, sw: 0, se: 0 };
        p.rect_filled(l.r(270.0, 684.0, 1120.0, 735.0), arriba, VERDE);
        let quien = self.nombre(self.ficha()).to_owned();
        let cabecera = match &vista {
            None => self.t("¡Pide una canción!", "Request a song!").to_owned(),
            Some(c) => match &c.fuente {
                Fuente::Externa(app) => format!("{} {app}", self.t("Sonando en", "Now playing on")),
                _ => format!("{} {}", self.t("Petición de", "Request from"), c.de.as_ref().unwrap_or(&quien)),
            },
        };
        texto(ui, l.p(695.0, 709.0), Align2::CENTER_CENTER, &cabecera, l.letra(35.0), BLANCO, 820.0 * l.esc);

        self.botones_de_letra(ui, l);
        if self.guardado.letra {
            self.dibujar_letra(ui, l);
        } else {
            self.portada_y_titulo(ui, l, vista.as_ref());
            self.bocadillo(ui, l);
        }
        self.baile(ui, l);
        self.cartel_de_anuncio(ui, l);

        // Barra negra: pulgares, cuántos lleva y el historial.
        // "Umazing!" hasta que se pulsa; una vez por canción.
        let dado = vista.as_ref().is_some_and(|c| self.umazed_a.as_ref().is_some_and(|(f, t)| *f == c.fuente && *t == c.titulo));
        let b = boton_umazing(ui, l.r(282.0, 1431.0, 528.0, 1520.0), dado);
        let veces = vista.as_ref().map_or(0, |c| self.likes_de(c));
        if b.clicked()
            && !dado
            && let Some(c) = &vista
        {
            self.umazed(c);
        }
        let n = ui.painter().text(l.p(558.0, 1478.0), Align2::LEFT_CENTER, cantidad(veces, self.guardado.idioma), l.letra(if veces < 1000 { 56.0 } else { 48.0 }), BLANCO);
        let palabra = if veces == 1 { self.t("vez", "Time") } else { self.t("veces", "Time(s)") };
        ui.painter().text(pos2(n.right() + 12.0 * l.esc, l.p(0.0, 1482.0).y), Align2::LEFT_CENTER, palabra, l.letra(40.0), BLANCO);
        let (b, r) = boton(ui, l, "historial", l.r(922.0, 1442.0, 1105.0, 1507.0), Color32::from_rgb(246, 246, 250), 33.0, Forma::Recta);
        texto(ui, r.center(), Align2::CENTER_CENTER, self.t("Historial", "History"), l.letra(33.0), MARRON, r.width() - 20.0 * l.esc);
        if b.clicked() {
            self.panel = Some(Panel::Historial);
        }
    }

    /// Durante un anuncio de YouTube. Cuando se puede saltar, encima sale el botón de YouTube; si no se
    /// encuentra dónde está, al pulsar el cartel se abre la ventana de YouTube Music.
    fn cartel_de_anuncio(&mut self, ui: &mut Ui, l: &Lienzo) {
        // En la esquina de la carátula, sin salirse de ella.
        let r = l.r(595.0, 1102.0, 893.0, 1160.0);
        // Con un panel delante, no: el recuadro es otra ventana y saldría por encima.
        let libre = self.panel.is_none();
        let cabe = self.anuncio && self.saltable && self.boton_de_yt && !self.yt_visible && self.ventana != 0;
        let k = ui.ctx().pixels_per_point();
        let sitio = (cabe && libre).then(|| [r.left(), r.top(), r.width(), r.height()].map(|x| (x * k).round() as i32));
        if self.recuadro != sitio
            && let Some(y) = &mut self.yt
        {
            let _ = y.mandar(&Orden::Recuadro { caja: self.ventana, sitio });
            if self.recuadro.is_none() {
                self.recuadro_desde = self.ahora();
            }
            self.recuadro = sitio;
        }
        if !self.anuncio || self.yt.is_none() {
            return;
        }
        let b = ui.interact(r, ui.scope_id().with("anuncio"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        // Si en unos segundos no ha salido, se vuelve a lo de abrir la ventana.
        let abrir = self.saltable && !(cabe && (self.recuadro_puesto || !libre || self.ahora() - self.recuadro_desde < 3.0));
        if cabe && self.recuadro_puesto {
            return;
        }
        let (s, fondo) = if abrir { (self.t("Saltar anuncio", "Skip ad"), VERDE) } else { (self.t("Anuncio de YouTube", "YouTube ad"), Color32::from_black_alpha(190)) };
        ui.painter().rect_filled(r, r.height() / 2.0, fondo);
        texto(ui, r.center(), Align2::CENTER_CENTER, s, l.letra(if abrir { 32.0 } else { 28.0 }), BLANCO, r.width() * 0.88);
        let ayuda = self.t("Abre la ventana de YouTube Music para que pulses «Saltar». Luego se esconde sola", "Opens YouTube Music's window so you can press Skip. It hides itself afterwards");
        if b.on_hover_text(ayuda).clicked()
            && let Some(y) = &mut self.yt
        {
            let _ = y.mandar(&Orden::VerAnuncio);
        }
    }

    /// Carátula, título y artista.
    fn portada_y_titulo(&mut self, ui: &mut Ui, l: &Lienzo, vista: Option<&Cancion>) {
        let p = ui.painter().clone();
        let cuadro = l.r(485.0, 752.0, 905.0, 1172.0);
        let portada = vista.and_then(|c| self.imagenes.ver(c.portada.as_deref(), true));
        self.caratula(ui, l, cuadro, portada.as_ref(), vista.map(|c| c.titulo.as_str()), 6.0);
        if self.cargando {
            p.rect_filled(cuadro, l.radio(6.0), Color32::from_black_alpha(110));
            egui::Spinner::new().color(BLANCO).paint_at(ui, Rect::from_center_size(cuadro.center(), vec2(80.0, 80.0) * l.esc));
        }
        if let Some(c) = vista {
            texto(ui, l.p(842.0, 1202.0), Align2::CENTER_CENTER, &c.titulo, l.letra(38.0), MARRON, 526.0 * l.esc);
            let debajo = if c.artista.is_empty() { c.album.clone() } else { c.artista.clone() };
            texto(ui, l.p(842.0, 1242.0), Align2::CENTER_CENTER, &debajo, l.letra(29.0), GRIS, 526.0 * l.esc);
        }
    }

    pub(super) fn caratula(&self, ui: &Ui, l: &Lienzo, r: Rect, t: Option<&egui::TextureHandle>, titulo: Option<&str>, radio: f32) {
        if let Some(t) = t {
            egui::Image::new(t).corner_radius(l.radio(radio)).paint_at(ui, r);
            return;
        }
        // Sin carátula: un disco con el color de la canción.
        let c = color(&self.ficha().color);
        let base = titulo.map_or(c, |t| egui::epaint::Hsva::new((super::numero(t) % 360) as f32 / 360.0, 0.42, 0.93, 1.0).into());
        let p = ui.painter();
        p.rect_filled(r, l.radio(radio), mezclar(base, BLANCO, 0.45));
        let m = r.width() * 0.36;
        p.circle_filled(r.center(), m, Color32::from_rgb(44, 38, 42));
        for k in [0.88, 0.74, 0.60] {
            p.circle_stroke(r.center(), m * k, Stroke::new((r.width() * 0.004).max(0.5), Color32::from_rgb(78, 70, 76)));
        }
        p.circle_filled(r.center(), m * 0.40, base);
        p.text(r.center(), Align2::CENTER_CENTER, "♪", egui::FontId::proportional(m * 0.5), BLANCO);
    }

    fn baile(&mut self, ui: &mut Ui, l: &Lienzo) {
        let zona = l.r(263.0, 1080.0, 563.0, 1420.0);
        let p = ui.painter().with_clip_rect(zona);
        // Sombras en el suelo.
        for (x, y, ancho) in [(330.0, 1391.0, 62.0), (454.0, 1403.0, 50.0)] {
            for i in 0..6 {
                let k = 1.0 - i as f32 * 0.14;
                p.add(egui::epaint::EllipseShape::filled(l.p(x, y), vec2(ancho * k, 9.5 * k) * l.esc, Color32::from_black_alpha(26)));
            }
        }
        let a = self.ambiente();
        let raton = ui.input(|i| i.pointer.hover_pos());
        // Mira un poco hacia el ratón cuando se le acerca.
        let giro = raton.filter(|p| zona.expand(120.0 * l.esc).contains(*p)).map_or(0.0, |p| ((p.x - zona.center().x) / zona.width()).clamp(-1.0, 1.0) * 0.45);
        let giro = ui.ctx().animate_value_with_time(ui.scope_id().with("giro"), giro, 0.25);
        self.chibi(ui, zona, l.r(270.0, 860.0, 860.0, 1421.0), a, giro);
        let r = ui.interact(l.r(377.0, 1190.0, 537.0, 1418.0), ui.scope_id().with("chibi"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if r.on_hover_text(self.t("Elegir quién baila", "Choose who dances")).clicked() {
            self.panel = Some(Panel::Personajes);
        }

        let ahora = self.ahora();
        if self.sonando() && ahora > self.nota {
            self.nota = ahora + 0.45;
            let x = if rand::random_bool(0.5) { rand::random_range(300.0..370.0) } else { rand::random_range(395.0..540.0) };
            self.particulas.push(Particula {
                letra: if rand::random_bool(0.5) { "♪" } else { "♫" },
                x,
                y: rand::random_range(1200.0..1290.0),
                vx: rand::random_range(-14.0..14.0),
                vy: -48.0,
                nace: ahora,
                vida: 1.7,
                color: Color32::from_rgb(250, 142, 190),
                talla: rand::random_range(32.0..46.0),
            });
        }
        self.particulas.retain(|x| ahora - x.nace < x.vida as f64);
        let p = ui.painter();
        for x in &self.particulas {
            let t = (ahora - x.nace) as f32;
            let k = t / x.vida;
            let vaiven = (t * 4.0 + x.x).sin() * 7.0;
            p.text(l.p(x.x + x.vx * t + vaiven, x.y + x.vy * t), Align2::CENTER_CENTER, x.letra, l.letra(x.talla), x.color.gamma_multiply((4.0 * k).min(1.0).min(2.0 * (1.0 - k))));
        }
    }

    /// La chibi colocada en `zona`, pero con sitio para moverse por todo `hueco` sin que se corte.
    fn chibi(&self, ui: &Ui, zona: Rect, hueco: Rect, a: Ambiente, giro: f32) {
        let aspecto = zona.width() / zona.height();
        let (k, d) = (zona.size() / hueco.size(), (zona.center() - hueco.center()) / hueco.size() * 2.0);
        let lente = glam::Mat4::from_translation(glam::vec3(d.x, -d.y, 0.0)) * glam::Mat4::from_scale(glam::vec3(k.x, k.y, 1.0));
        self.en_3d(ui, hueco, move |e, p| {
            // Mientras se prepara otro chibi, la postura ya es la del nuevo.
            if let (Some(c), Some((de, postura))) = (&e.motor.chibi, &e.postura)
                && Arc::ptr_eq(&c.modelo, de)
            {
                c.mover(p.gl(), postura);
            }
            e.motor.baile(p, aspecto, &a, giro, lente)
        });
    }

    fn bocadillo(&self, ui: &Ui, l: &Lienzo) {
        let r = l.r(648.0, 1268.0, 1106.0, 1408.0);
        let p = ui.painter();
        let borde = Stroke::new(3.5 * l.esc, Color32::from_rgb(205, 196, 200));
        p.rect(r, l.radio(14.0), BLANCO, borde, StrokeKind::Middle);
        let (a, punta, b) = (l.p(648.0, 1350.0), l.p(624.0, 1366.0), l.p(648.0, 1382.0));
        p.add(Shape::convex_polygon(vec![a + vec2(3.0 * l.esc, 0.0), punta, b + vec2(3.0 * l.esc, 0.0)], BLANCO, Stroke::NONE));
        p.line_segment([a, punta], borde);
        p.line_segment([punta, b], borde);
        // El comentario se encoge hasta que cabe entero.
        let dentro = r.shrink2(vec2(18.0, 9.0) * l.esc);
        let mut talla = 31.0;
        loop {
            let g = p.layout(self.comentario.clone(), l.letra(talla), MARRON, dentro.width());
            if g.size().y <= dentro.height() || talla < 15.0 {
                let y = (dentro.height() - g.size().y).max(0.0) / 2.0;
                p.with_clip_rect(r).galley(dentro.min + vec2(0.0, y), g, MARRON);
                return;
            }
            talla -= 1.0;
        }
    }

    fn umazed(&mut self, c: &Cancion) {
        let lo = self.guardado.historial.iter().position(|a| a.cancion.fuente == c.fuente);
        if let Some(i) = lo {
            self.guardado.historial[i].umazed += 1;
        } else {
            self.guardado.anotar(c).umazed = 1;
        }
        self.umazed_a = Some((c.fuente.clone(), c.titulo.clone()));
        if self.duraciones.contains_key("umazing_gesto") && self.danza.fase != Fase::Gesto {
            let ahora = self.ahora();
            self.danza.cambiar(Fase::Gesto, None, ahora);
        }
        self.cambiado();
        let ahora = self.ahora();
        for i in 0..9 {
            let a = i as f32 / 9.0 * std::f32::consts::TAU;
            self.particulas.push(Particula {
                letra: ["★", "♥", "✦"][i % 3],
                x: 462.0,
                y: 1290.0,
                vx: a.cos() * 85.0,
                vy: a.sin() * 85.0 - 45.0,
                nace: ahora,
                vida: 1.1,
                color: [Color32::from_rgb(255, 200, 40), ROSA, AZUL][i % 3],
                talla: 40.0,
            });
        }
        self.comentar();
    }

    fn botones(&mut self, ui: &mut Ui, l: &Lienzo) {
        ui.painter().rect_filled(l.r(281.0, 1569.0, 1107.0, 1649.0), l.radio(40.0), Color32::from_black_alpha(238));
        let s = self.t("Peticiones de las demás", "Enable other listeners' requests");
        texto(ui, l.p(618.0, 1610.0), Align2::CENTER_CENTER, s, l.letra(39.0), BLANCO, 570.0 * l.esc);
        if interruptor(ui, l, "ajenas", l.r(932.0, 1579.0, 1098.0, 1641.0), self.guardado.peticiones_ajenas) {
            self.guardado.peticiones_ajenas ^= true;
            self.cambiado();
        }

        let (b, r) = boton(ui, l, "anterior", l.r(28.0, 1737.0, 207.0, 1847.0), BLANCO, 20.0, Forma::Flecha);
        texto(ui, r.center() + vec2(10.0 * l.esc, 0.0), Align2::CENTER_CENTER, self.t("Atrás", "Back"), l.letra(40.0), MARRON, r.width() * 0.78);
        if b.on_hover_text(self.t("Canción anterior", "Previous song")).clicked() {
            self.anterior();
        }
        let (b, r) = boton(ui, l, "pedir", l.r(478.0, 1737.0, 913.0, 1847.0), VERDE, 16.0, Forma::Recta);
        texto(ui, r.center(), Align2::CENTER_CENTER, self.t("Pedir canción", "Request Song"), l.letra(50.0), BLANCO, r.width() * 0.92);
        if b.clicked() {
            self.abrir_pedir();
        }
        if !self.guardado.cola.is_empty() {
            let c = l.p(905.0, 1742.0);
            ui.painter().circle(c, 27.0 * l.esc, Color32::from_rgb(240, 60, 70), Stroke::new(3.0 * l.esc, BLANCO));
            ui.painter().text(c, Align2::CENTER_CENTER, self.guardado.cola.len().to_string(), l.letra(32.0), BLANCO);
        }

        // Bucle: dos flechas en círculo, en verde cuando está puesto.
        let si = self.guardado.en_bucle;
        let (b, r) = boton(ui, l, "bucle", l.r(279.0, 1737.0, 405.0, 1847.0), if si { VERDE } else { BLANCO }, 18.0, Forma::Recta);
        let c = pos2(r.center().x, r.top() + 38.0 * l.esc);
        let tinta = if si { BLANCO } else { Color32::from_rgb(168, 92, 38) };
        for media in [0.0, std::f32::consts::PI] {
            let q = |a: f32, radio: f32| c + vec2((a + media).cos(), (a + media).sin()) * radio * l.esc;
            ui.painter().add(Shape::line((0..=12).map(|i| q(0.25 + i as f32 / 12.0 * 2.1, 19.0)).collect(), Stroke::new(6.5 * l.esc, tinta)));
            ui.painter().add(Shape::convex_polygon(vec![q(2.25, 8.0), q(2.25, 30.0), q(2.95, 19.0)], tinta, Stroke::NONE));
        }
        texto(ui, pos2(r.center().x, r.top() + 82.0 * l.esc), Align2::CENTER_CENTER, self.t("Bucle", "Loop"), l.letra(31.0), if si { BLANCO } else { MARRON }, r.width() * 0.9);
        let ayuda = if si { self.t("Repitiendo esta canción", "Repeating this song") } else { self.t("Repetir la canción sin parar", "Repeat the song over and over") };
        if b.on_hover_text(ayuda).clicked() {
            self.guardado.en_bucle ^= true;
            self.cambiado();
        }

        let hay = self.a_la_vista().is_some();
        for (id, x, es, en) in [("siguiente", 1066.0, "Siguiente", "Next"), ("parar", 1210.0, "", "")] {
            let (b, r) = boton(ui, l, id, l.r(x, 1737.0, x + 126.0, 1847.0), BLANCO, 18.0, Forma::Recta);
            let c = pos2(r.center().x, r.top() + 38.0 * l.esc);
            let q = |x: f32, y: f32| c + vec2(x, y) * l.esc;
            let marron = Color32::from_rgb(168, 92, 38);
            let p = ui.painter();
            let suena = hay && if self.actual.is_some() { !self.pausada } else { self.sonando() };
            let s = if id == "siguiente" {
                p.add(Shape::convex_polygon(vec![q(-17.0, -17.0), q(10.0, 0.0), q(-17.0, 17.0)], marron, Stroke::NONE));
                p.rect_filled(Rect::from_min_max(q(11.0, -17.0), q(18.0, 17.0)), 1.0, marron);
                self.t(es, en)
            } else if suena {
                p.rect_filled(Rect::from_center_size(c, vec2(36.0, 36.0) * l.esc), l.radio(4.0), marron);
                self.t("Parar", "Stop")
            } else {
                p.add(Shape::convex_polygon(vec![q(-13.0, -19.0), q(19.0, 0.0), q(-13.0, 19.0)], marron, Stroke::NONE));
                self.t("Tocar", "Play")
            };
            texto(ui, pos2(r.center().x, r.top() + 82.0 * l.esc), Align2::CENTER_CENTER, s, l.letra(31.0), MARRON, r.width() * 0.9);
            if b.clicked() {
                if id == "siguiente" { self.siguiente() } else { self.pausar() }
            }
        }
    }

    fn mensaje(&mut self, ui: &Ui, l: &Lienzo) {
        let ahora = self.ahora();
        self.aviso.take_if(|(_, hasta)| *hasta <= ahora);
        let (s, queda) = match (&self.aviso, self.llega) {
            (Some((s, hasta)), _) => (s.clone(), hasta - ahora),
            // Lo normal es que tarde décimas; se dice solo si va para largo.
            (None, Some(desde)) if ahora - desde > 0.6 => (self.t("Trayéndola del juego…", "Loading from the game…").into(), 1.0),
            (None, Some(_)) => return ui.ctx().request_repaint_after(std::time::Duration::from_millis(200)),
            _ => return,
        };
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        let k = (queda * 3.0).min(1.0) as f32;
        let p = ui.painter();
        let g = p.layout(s, l.letra(34.0), BLANCO, 1000.0 * l.esc);
        let r = Rect::from_center_size(l.p(695.0, 1912.0), g.size() + vec2(60.0, 34.0) * l.esc);
        p.rect_filled(r, l.radio(24.0), Color32::from_rgba_unmultiplied(52, 32, 28, 238).gamma_multiply(k));
        p.galley(r.center() - g.size() / 2.0, g, BLANCO.gamma_multiply(k));
    }

    // ---------------------------------------------------------------- ventanas

    fn ventana(&mut self, ui: &mut Ui, zona: Rect, l: &Lienzo, panel: Panel) {
        // Detrás se sigue viendo la caja, desenfocada.
        let radio = 22.0 * l.esc * ui.ctx().pixels_per_point();
        let escena = self.escena.clone();
        ui.painter().add(PaintCallback {
            rect: zona,
            callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                let [ancho, alto] = info.screen_size_px;
                escena.lock().unwrap().motor.desenfocar(painter.gl(), ancho as i32, alto as i32, radio);
            })),
        });
        let r = if panel == Panel::Pedir { l.r(192.0, 125.0, 1203.0, 1876.0) } else { l.r(70.0, 150.0, 1320.0, 1850.0) };
        let fuera = ui.interact(zona, ui.scope_id().with("fuera"), Sense::click());
        ui.interact(r, ui.scope_id().with("dentro"), Sense::click());
        if fuera.clicked() {
            self.panel = None;
        }
        let titulo = match panel {
            Panel::Pedir => return self.ventana_pedir(ui, l),
            Panel::Historial => self.t("Historial", "History"),
            Panel::Menu => self.t("Menú", "Menu"),
            Panel::Personajes => self.t("¿Quién baila?", "Who dances?"),
            Panel::Bailes => self.t("Elige el baile", "Choose the dance"),
            Panel::Trajes => self.t("Elige el traje", "Choose the outfit"),
            Panel::Mods => "Mods",
            Panel::Extensiones => self.t("Extensiones", "Extensions"),
            Panel::Amigos => self.t("Amigos", "Friends"),
        };
        self.marco(ui, l, r, 94.0, titulo);
        let x = l.r(1225.0, 158.0, 1305.0, 236.0);
        let cerrar = ui.interact(x, ui.scope_id().with("cerrar"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let m = 17.0 * l.esc;
        for s in [1.0, -1.0] {
            ui.painter().line_segment([x.center() + vec2(-m, -m * s), x.center() + vec2(m, m * s)], Stroke::new(8.0 * l.esc, BLANCO));
        }
        if cerrar.clicked() {
            self.panel = None;
        }
        let dentro = l.r(105.0, 268.0, 1285.0, 1825.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(dentro), |ui| {
            Self::estilo(ui, l);
            ui.set_clip_rect(dentro);
            match panel {
                Panel::Historial => self.panel_historial(ui, l),
                Panel::Menu => self.panel_menu(ui, l),
                Panel::Bailes => self.panel_bailes(ui, l),
                Panel::Trajes => self.panel_trajes(ui, l),
                Panel::Mods => self.panel_mods(ui, l),
                Panel::Extensiones => self.panel_extensiones(ui, l),
                Panel::Amigos => self.panel_amigos(ui, l),
                _ => self.panel_personajes(ui, l),
            }
        });
    }

    pub(super) fn estilo(ui: &mut Ui, l: &Lienzo) {
        let e = ui.style_mut();
        for (estilo, talla) in [(egui::TextStyle::Body, 34.0), (egui::TextStyle::Button, 34.0), (egui::TextStyle::Small, 27.0), (egui::TextStyle::Heading, 40.0)] {
            e.text_styles.insert(estilo, l.letra(talla));
        }
        e.spacing.item_spacing = vec2(14.0, 14.0) * l.esc;
        e.spacing.button_padding = vec2(22.0, 11.0) * l.esc;
        e.spacing.interact_size.y = 68.0 * l.esc;
        e.visuals.override_text_color = Some(MARRON);
        e.visuals.selection.bg_fill = VERDE.gamma_multiply(0.55);
        for w in [&mut e.visuals.widgets.inactive, &mut e.visuals.widgets.hovered, &mut e.visuals.widgets.active] {
            w.corner_radius = l.radio(12.0);
        }
    }

    /// Una canción con sus botones; devuelve cuál se ha pulsado.
    fn fila(&mut self, ui: &mut Ui, l: &Lienzo, id: impl std::hash::Hash + std::fmt::Debug, c: &Cancion, extra: &str, botones: &[&str]) -> Option<usize> {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 104.0 * l.esc), Sense::hover());
        if !ui.is_rect_visible(r) {
            return None;
        }
        let id = ui.scope_id().with(id);
        ui.painter().rect_filled(r, l.radio(14.0), if resp.contains_pointer() { Color32::from_rgb(240, 247, 228) } else { BLANCO });
        ui.painter().rect_stroke(r, l.radio(14.0), Stroke::new(1.0, Color32::from_rgb(232, 224, 220)), StrokeKind::Inside);
        let foto = Rect::from_min_size(r.min + vec2(9.0, 9.0) * l.esc, vec2(86.0, 86.0) * l.esc);
        let t = self.imagenes.ver(c.portada.as_deref(), false);
        self.caratula(ui, l, foto, t.as_ref(), Some(&c.titulo), 8.0);
        let mut derecha = r.right() - 12.0 * l.esc;
        let mut pulsado = None;
        for (i, b) in botones.iter().enumerate().rev() {
            let ancho = if b.chars().count() > 2 { 150.0 } else { 72.0 } * l.esc;
            let br = Rect::from_min_max(pos2(derecha - ancho, r.center().y - 32.0 * l.esc), pos2(derecha, r.center().y + 32.0 * l.esc));
            let resp = ui.interact(br, id.with(i), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let base = if i == 0 { VERDE } else { Color32::from_rgb(232, 226, 222) };
            ui.painter().rect_filled(br, l.radio(14.0), if resp.hovered() { mezclar(base, BLANCO, 0.25) } else { base });
            texto(ui, br.center(), Align2::CENTER_CENTER, b, l.letra(33.0), if i == 0 { BLANCO } else { MARRON }, br.width() * 0.92);
            if resp.clicked() {
                pulsado = Some(i);
            }
            derecha -= ancho + 10.0 * l.esc;
        }
        let x = foto.right() + 18.0 * l.esc;
        let ancho = derecha - x - 8.0 * l.esc;
        texto(ui, pos2(x, r.top() + 34.0 * l.esc), Align2::LEFT_CENTER, &c.titulo, l.letra(34.0), MARRON, ancho);
        let mut debajo = c.artista.clone();
        if c.duracion > 0.0 {
            debajo = format!("{}{debajo}", if debajo.is_empty() { minutos(c.duracion) } else { format!("{} · ", minutos(c.duracion)) });
        }
        if !extra.is_empty() {
            debajo = if debajo.is_empty() { extra.into() } else { format!("{extra} · {debajo}") };
        }
        texto(ui, pos2(x, r.top() + 74.0 * l.esc), Align2::LEFT_CENTER, &debajo, l.letra(27.0), GRIS, ancho);
        pulsado
    }

    pub(super) fn spotify_sin_conectar(&mut self, ui: &mut Ui, l: &Lienzo) {
        egui::ScrollArea::vertical().id_salt("sp").auto_shrink(false).show(ui, |ui| {
            ui.heading("Spotify Premium");
            ui.label(self.t(
                "Para buscar y pedir canciones, Spotify exige que cada persona cree su propia clave gratuita:",
                "To search and request songs, Spotify requires everyone to create their own free key:",
            ));
            ui.label(self.t("1. Entra en el panel de Spotify con tu cuenta y pulsa «Create app».", "1. Sign in to the Spotify dashboard and press “Create app”."));
            if ui.button("developer.spotify.com/dashboard").clicked() {
                abrir_web("https://developer.spotify.com/dashboard");
            }
            ui.label(self.t("2. En «Redirect URI» pon exactamente esto y marca «Web API»:", "2. As “Redirect URI” use exactly this, and tick “Web API”:"));
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(spotify::REDIRECCION).background_color(Color32::from_rgb(238, 232, 226)));
                if ui.button(self.t("Copiar", "Copy")).clicked() {
                    ui.ctx().copy_text(spotify::REDIRECCION.into());
                }
            });
            ui.label(self.t("3. Copia aquí el «Client ID» y conecta:", "3. Paste the “Client ID” here and connect:"));
            ui.horizontal(|ui| {
                let caja = egui::TextEdit::singleline(&mut self.guardado.spotify_id).hint_text("Client ID").desired_width(690.0 * l.esc).margin(vec2(18.0, 14.0) * l.esc);
                if ui.add(caja).changed() {
                    self.guardar_a = Some(self.reloj.elapsed().as_secs_f64() + 1.0);
                }
                let b = egui::Button::new(egui::RichText::new(self.t("Conectar", "Connect")).color(BLANCO)).fill(VERDE);
                if ui.add_enabled(!self.sp_ocupado, b).clicked() {
                    self.conectar_spotify();
                }
            });
            if self.sp_ocupado {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(self.t("Da permiso en el navegador…", "Allow access in your browser…"));
                });
            }
            ui.separator();
            ui.heading(self.t("Spotify gratis", "Spotify Free"));
            ui.label(self.t(
                "Pon la música en Spotify (la app o la web): la caja la reconoce sola, enseña la carátula, baila y puede pausar y saltar. Spotify no deja que otras apps elijan canciones sin Premium.",
                "Play music in Spotify (app or web): the jukebox picks it up, shows the cover, dances, and can pause and skip. Spotify doesn't let other apps choose songs without Premium.",
            ));
            if ui.button(self.t("Abrir Spotify", "Open Spotify")).clicked() {
                abrir_web("https://open.spotify.com/");
            }
        });
    }

    pub(super) fn listas_de_spotify(&mut self, ui: &mut Ui) {
        if self.sp_listas.is_empty() {
            if ui.button(self.t("Ver mis listas", "Show my playlists")).clicked() {
                self.cargar_listas_spotify();
            }
        } else {
            let mut abrir = None;
            egui::ScrollArea::horizontal().id_salt("listas").auto_shrink([false, true]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    for x in &self.sp_listas {
                        let n = if x.id.is_empty() { self.t("♥ Me gusta", "♥ Liked").to_owned() } else { x.nombre.clone() };
                        if ui.button(n).clicked() {
                            abrir = Some(x.id.clone());
                        }
                    }
                });
            });
            if let Some(id) = abrir {
                self.sp_abierta = self.sp_listas.iter().find(|x| x.id == id).map(|x| (x.nombre.clone(), x.id.clone()));
                let li = self.listas.entry(Pestana::Spotify).or_default();
                li.turno += 1;
                li.buscando = true;
                li.error = None;
                let turno = li.turno;
                self.con_spotify(move |s| s.de_lista(&id), move |a, r| a.encontrado(Pestana::Spotify, turno, r));
            }
            if let Some((nombre, id)) = self.sp_abierta.clone()
                && self.listas.get(&Pestana::Spotify).is_some_and(|l| !l.buscando && !l.canciones.is_empty())
                && ui.button(self.t("Guardar como playlist", "Save as playlist")).clicked()
            {
                let canciones = self.listas[&Pestana::Spotify].canciones.clone();
                self.guardar_playlist(crate::cancion::Playlist { nombre, de: format!("sp:{id}"), canciones });
            }
        }
    }

    fn conectar_spotify(&mut self) {
        let id = self.guardado.spotify_id.trim().to_owned();
        self.guardado.spotify_id = id.clone();
        self.guardar();
        self.sp_ocupado = true;
        self.con_spotify(
            move |s| {
                *s = spotify::Spotify::nuevo(&id);
                s.conectar()
            },
            |a, r| {
                a.sp_ocupado = false;
                match r {
                    Ok(()) => {
                        a.sp_conectado = true;
                        a.cargar_listas_spotify();
                        let s = a.t("¡Spotify conectado!", "Spotify connected!");
                        a.avisar(s);
                    }
                    Err(e) => a.avisar(format!("{e:#}")),
                }
            },
        );
    }

    fn panel_historial(&mut self, ui: &mut Ui, l: &Lienzo) {
        if self.guardado.historial.is_empty() {
            ui.label(self.t("Aquí saldrán las canciones que vayas pidiendo.", "The songs you request will show up here."));
            return;
        }
        let n = self.guardado.historial.len();
        let mut elegida = None;
        egui::ScrollArea::vertical().id_salt("historial").auto_shrink(false).show_rows(ui, 104.0 * l.esc, n, |ui, filas| {
            for f in filas {
                let i = n - 1 - f;
                let a = self.guardado.historial[i].clone();
                let extra = format!("♥ {} · ×{}", cantidad(self.likes_de(&a.cancion), self.guardado.idioma), a.veces);
                let puede = self.se_puede(&a.cancion);
                let pedir = self.t("Pedir", "Request");
                let botones: &[&str] = if puede { &[pedir, "▶"] } else { &[] };
                if let Some(b) = self.fila(ui, l, ("h", i), &a.cancion, &extra, botones) {
                    elegida = Some((a.cancion, b == 1));
                }
            }
        });
        if let Some((c, ya)) = elegida {
            self.pedir(Cancion { de: None, ..c }, ya); // ahora la pide quien usa la app
        }
    }

    fn panel_personajes(&mut self, ui: &mut Ui, l: &Lienzo) {
        let mut elegido = None;
        let pista = self.t("Buscar", "Search");
        ui.add(egui::TextEdit::singleline(&mut self.filtro).hint_text(pista).desired_width(f32::INFINITY).margin(vec2(18.0, 14.0) * l.esc));
        let azar = self.t("♪ Una distinta en cada canción", "♪ A different one for each song");
        if ui.selectable_label(self.guardado.personaje.is_none(), azar).clicked() {
            elegido = Some(None);
        }
        let f = self.filtro.to_lowercase();
        egui::ScrollArea::vertical().id_salt("personajes").auto_shrink(false).show(ui, |ui| {
            let ancho = (ui.available_width() - 40.0 * l.esc) / 2.0;
            egui::Grid::new("p").num_columns(2).spacing(vec2(14.0, 10.0) * l.esc).show(ui, |ui| {
                for (n, p) in self.datos.personajes.iter().filter(|p| f.is_empty() || [&p.nombre, &p.nombre_en, &p.nombre_jp].iter().any(|n| n.to_lowercase().contains(&f))).enumerate() {
                    let (r, resp) = ui.allocate_exact_size(vec2(ancho, 72.0 * l.esc), Sense::click());
                    let esta = self.guardado.personaje == Some(p.id);
                    let c = color(&p.color);
                    let fondo = if esta { mezclar(c, BLANCO, 0.45) } else if resp.hovered() { mezclar(c, BLANCO, 0.75) } else { BLANCO };
                    ui.painter().rect(r, l.radio(14.0), fondo, Stroke::new(1.0, Color32::from_rgb(232, 224, 220)), StrokeKind::Inside);
                    ui.painter().circle_filled(pos2(r.left() + 36.0 * l.esc, r.center().y), 15.0 * l.esc, c);
                    texto(ui, pos2(r.left() + 66.0 * l.esc, r.center().y), Align2::LEFT_CENTER, self.nombre(p), l.letra(32.0), MARRON, r.width() - 80.0 * l.esc);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        elegido = Some(Some(p.id));
                    }
                    if n % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
        });
        if let Some(e) = elegido {
            self.guardado.personaje = e;
            self.cambiado();
            if let Some(id) = e {
                self.poner_personaje(id);
            }
            self.panel = None;
        }
    }

    /// La chibi en grande, para ver cómo queda lo que se elige.
    fn probador(&mut self, ui: &mut Ui, l: &Lienzo) {
        let marco = l.r(105.0, 268.0, 1285.0, 1090.0);
        ui.painter().rect(marco, l.radio(18.0), Color32::from_rgb(255, 247, 236), Stroke::new(3.0 * l.esc, Color32::from_rgb(236, 224, 210)), StrokeKind::Inside);
        // A tamaño normal son casi el doble de altas: se ven desde más lejos.
        let k = if self.guardado.modelo_normal { 0.68 } else { 1.0 };
        let p = |x: f32, y: f32| l.p(695.0 + (x - 695.0) * k, 1050.0 + (y - 1050.0) * k);
        for (x, y, talla) in [(795.0, 1035.0, vec2(120.0, 22.0)), (500.0, 1006.0, vec2(150.0, 20.0))] {
            ui.painter().add(egui::epaint::EllipseShape::filled(p(x, y), talla * k * l.esc, Color32::from_black_alpha(40)));
        }
        let a = self.ambiente();
        self.chibi(ui, Rect::from_min_max(p(337.0, 280.0), p(1053.0, 1092.0)), marco.shrink(4.0 * l.esc), a, 0.0);
    }

    fn nombre_de_traje(&self, id: &str) -> String {
        match self.ficha().trajes.iter().find(|t| t.id == id) {
            Some(t) => self.del_juego(&t.nombre_en, &t.nombre_jp).into(),
            None if self.con_uniforme() => self.t("Uniforme de Tracen", "Tracen uniform").into(),
            None => self.t("El suyo", "Their own outfit").into(),
        }
    }

    /// Los personajes no jugables no tienen uniforme: siempre van con su ropa.
    fn con_uniforme(&self) -> bool {
        self.ficha().trajes.iter().any(|t| !t.id.starts_with("mod:"))
    }

    fn panel_trajes(&mut self, ui: &mut Ui, l: &Lienzo) {
        self.probador(ui, l);
        let quien = self.nombre(self.ficha()).to_owned();
        texto(ui, l.p(130.0, 310.0), Align2::LEFT_CENTER, &quien, l.letra(40.0), MARRON, 700.0 * l.esc);
        if casilla(ui, l, l.r(860.0, 284.0, 1268.0, 344.0), false, self.t("Cambiar personaje", "Change character")) {
            self.panel = Some(Panel::Personajes);
        }
        let ids: Vec<String> = std::iter::once(String::new()).chain(self.ficha().trajes.iter().map(|t| t.id.clone())).collect();
        ui.scope_builder(egui::UiBuilder::new().max_rect(l.r(105.0, 1116.0, 1285.0, 1705.0)), |ui| {
            egui::ScrollArea::vertical().id_salt("trajes").auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 18.0 * l.esc;
                for id in &ids {
                    let (r, _) = ui.allocate_exact_size(vec2(1180.0, 100.0) * l.esc, Sense::hover());
                    if casilla(ui, l, r, self.traje == *id, &self.nombre_de_traje(id)) {
                        self.poner_traje(id.clone());
                    }
                }
            });
        });
        if ids.len() == 1 {
            let y = 1238.0;
            let s = self.t("Este personaje no tiene más trajes.", "This character has no other outfits.");
            texto(ui, l.p(695.0, y + 20.0), Align2::CENTER_CENTER, s, l.letra(32.0), MARRON, 1150.0 * l.esc);
        }
        let s = self.t("Que todas salgan con su propio traje", "Everyone in their own outfit");
        ui.scope_builder(egui::UiBuilder::new().max_rect(l.r(105.0, 1720.0, 1285.0, 1810.0)), |ui| {
            if ui.checkbox(&mut self.guardado.cada_una_con_el_suyo, s).changed() {
                self.cambiado();
                self.vestir();
            }
        });
    }

    /// Los bailes de la caja, con la chibi haciendo el elegido.
    fn panel_bailes(&mut self, ui: &mut Ui, l: &Lienzo) {
        self.probador(ui, l);
        let mut elegido = None;
        if casilla(ui, l, l.r(105.0, 1120.0, 1285.0, 1220.0), self.guardado.baile.is_none(), self.t("♪ Que vaya cambiando solo", "♪ Let it change by itself")) {
            elegido = Some(None);
        }
        for (i, b) in self.datos.bailes.iter().enumerate() {
            let (x, y) = (105.0 + (i % 4) as f32 * 298.0, 1246.0 + (i / 4) as f32 * 126.0);
            let s = format!("{} {}", self.t("Baile", "Dance"), i + 1);
            if casilla(ui, l, l.r(x, y, x + 286.0, y + 104.0), self.guardado.baile.as_ref() == Some(&b.nombre), &s) {
                elegido = Some(Some(b.nombre.clone()));
            }
        }
        if let Some(e) = elegido {
            self.elegir_baile(e);
        }
    }

    fn elegir_baile(&mut self, b: Option<String>) {
        self.guardado.baile = b;
        self.cambiado();
        self.danza_nueva();
    }

    fn panel_menu(&mut self, ui: &mut Ui, l: &Lienzo) {
        ui.spacing_mut().item_spacing.y = 22.0 * l.esc;
        egui::ScrollArea::vertical().id_salt("menu").auto_shrink(false).show(ui, |ui| {
            if let Some(n) = self.nueva.clone() {
                ui.horizontal(|ui| {
                    let s = match self.bajando {
                        Some(k) => format!("{} {:.0}%", self.t("Bajando…", "Downloading…"), k * 100.0),
                        None => format!("{} {}", self.t("Actualizar a la", "Update to"), n.version),
                    };
                    if ui.add_enabled(self.bajando.is_none(), egui::Button::new(egui::RichText::new(s).color(BLANCO)).fill(VERDE)).clicked() {
                        self.actualizar();
                    }
                    if ui.button(self.t("Qué trae", "What's new")).clicked() {
                        crate::abrir_web(&n.pagina);
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.label(self.t("Idioma", "Language"));
                for (i, n) in [(Idioma::Espanol, "Español"), (Idioma::Ingles, "English"), (Idioma::Japones, "日本語")] {
                    if ui.selectable_label(self.guardado.idioma == i, n).clicked() {
                        self.cambiar_idioma(i);
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label(self.t("Personajes de", "Characters from"));
                for (j, n) in [("global", "Global"), ("jp", self.t("Japón", "Japan"))] {
                    if ui.selectable_label(self.guardado.juego == j, n).clicked() && self.guardado.juego != j {
                        self.cambiar_juego(j);
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label(self.t("Modelos", "Models"));
                for (normal, n) in [(false, self.t("Chibi", "Chibi")), (true, self.t("Normal", "Normal"))] {
                    if ui.selectable_label(self.guardado.modelo_normal == normal, n).clicked() {
                        self.poner_modelo_normal(normal);
                    }
                }
            });
            ui.horizontal(|ui| {
                let quien = match self.guardado.personaje {
                    Some(_) => self.nombre(self.ficha()).to_owned(),
                    None => self.t("una distinta cada vez", "a different one each time").into(),
                };
                ui.label(format!("{}: {quien}", self.t("Baila", "Dancer")));
                if ui.button(self.t("Cambiar", "Change")).clicked() {
                    self.panel = Some(Panel::Personajes);
                }
            });
            ui.horizontal(|ui| {
                let cual = if self.guardado.personaje.is_none() && self.guardado.cada_una_con_el_suyo {
                    self.t("cada una con el suyo", "Their own outfit").to_owned()
                } else {
                    self.nombre_de_traje(&self.traje)
                };
                ui.add(egui::Label::new(format!("{}: {cual}", self.t("Traje", "Outfit"))).truncate());
                if ui.button(self.t("Cambiar traje", "Change outfit")).clicked() {
                    self.panel = Some(Panel::Trajes);
                }
            });
            ui.horizontal(|ui| {
                let cual = match self.guardado.baile.as_ref().and_then(|b| self.datos.bailes.iter().position(|x| x.nombre == *b)) {
                    Some(n) => (n + 1).to_string(),
                    None => self.t("va cambiando solo", "changes by itself").into(),
                };
                ui.label(format!("{}: {cual}", self.t("Baile", "Dance")));
                if ui.button(self.t("Elegir baile", "Choose dance")).clicked() {
                    self.panel = Some(Panel::Bailes);
                }
            });
            ui.horizontal(|ui| {
                ui.label(self.t("Amigos", "Friends"));
                let n = self.pendientes_de_amigos();
                let s = self.t("Playlists y peticiones", "Playlists and requests");
                let b = if n == 0 { egui::Button::new(s) } else { egui::Button::new(egui::RichText::new(format!("{s} ({n})")).color(BLANCO)).fill(VERDE) };
                if ui.add(b).clicked() {
                    self.panel = Some(Panel::Amigos);
                }
            });
            ui.horizontal(|ui| {
                let n = self.mods.iter().filter(|m| m.activo).count();
                ui.label(if n == 0 { "Mods".to_owned() } else { format!("Mods: {n}") });
                let b = ui.button(self.t("Modelos y trajes tuyos", "Your own models and outfits"));
                if b.on_hover_text(self.t("Añadir personajes y trajes, o cambiar los del juego", "Add characters and outfits, or replace the game's")).clicked() {
                    self.panel = Some(Panel::Mods);
                }
            });
            ui.horizontal(|ui| {
                ui.label(self.t("Fondo en pantalla completa", "Fullscreen background"));
                let s = if self.pared.is_some() { self.t("Cambiar imagen", "Change image") } else { self.t("Elegir imagen", "Choose image") };
                if ui.button(s).clicked() {
                    let filtro = self.t("Imágenes", "Images");
                    self.aparte(
                        move || rfd::FileDialog::new().add_filter(filtro, &["png", "jpg", "jpeg", "webp", "gif", "bmp"]).pick_file(),
                        |a, r| if let Some(r) = r { a.poner_pared(r) },
                    );
                }
                if self.pared.is_some() && ui.button(self.t("Quitar", "Remove")).clicked() {
                    self.quitar_pared();
                }
            });
            if ui.button(self.t("Pantalla completa (F11)", "Fullscreen (F11)")).clicked() {
                self.pantalla_completa();
                self.panel = None;
            }
            let s = self.t("Reaccionar a lo que suene en otros programas", "React to music from other apps");
            if ui.checkbox(&mut self.guardado.escuchar_otros, s).changed() {
                self.cambiado();
            }
            if crate::preparar::extractor(&self.base).is_some() {
                let s = self.t("Buscar novedades en el juego", "Look for new content");
                if ui.button(s).on_hover_text(self.t("Personajes y canciones que el juego haya descargado desde la última vez", "Characters and songs the game has downloaded since last time")).clicked()
                    && let Ok(e) = std::env::current_exe()
                    && std::process::Command::new(e).arg("--preparar").spawn().is_ok()
                {
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            ui.separator();
            ui.heading("YouTube Music");
            ui.label(self.t(
                "Suena en su propia ventana, que normalmente está oculta. Ábrela para iniciar sesión o ver el vídeo.",
                "It plays in its own window, usually hidden. Open it to sign in or watch the video.",
            ));
            let s = if self.yt_visible { self.t("Ocultar la ventana", "Hide the window") } else { self.t("Mostrar la ventana", "Show the window") };
            ui.horizontal(|ui| {
                if ui.button(s).clicked() {
                    self.ventana_yt(!self.yt_visible);
                }
                if ui.button(self.t("Extensiones", "Extensions")).on_hover_text(self.t("Ponle extensiones de Chrome", "Add Chrome extensions to it")).clicked() {
                    self.ver_extensiones();
                }
            });
            ui.separator();
            ui.heading("Spotify");
            if self.sp_conectado {
                ui.horizontal(|ui| {
                    ui.label(self.t("Conectado", "Connected"));
                    if ui.button(self.t("Desconectar", "Disconnect")).clicked() {
                        self.con_spotify(|s| s.desconectar(), |_, _| {});
                        self.sp_conectado = false;
                        self.sp_listas.clear();
                    }
                });
            } else if ui.button(self.t("Conectar…", "Connect…")).clicked() {
                self.cambiar_pestana(Pestana::Spotify);
                self.panel = Some(Panel::Pedir);
            }
            ui.separator();
            ui.heading(format!("Umajukebox {}", env!("CARGO_PKG_VERSION")));
            if !crate::novedades::REPO.is_empty() {
                let s = self.t("Avisarme de las versiones nuevas", "Tell me about new versions");
                if ui.checkbox(&mut self.guardado.buscar_version, s).changed() {
                    self.cambiado();
                }
                if ui.button(self.t("Página del proyecto", "Project page")).clicked() {
                    crate::abrir_web(&format!("https://github.com/{}", crate::novedades::REPO));
                }
            }
            ui.add(egui::Label::new(egui::RichText::new(self.t(
                "Hecho por aficionados. Umamusume: Pretty Derby es de Cygames, Inc., que no tiene nada que ver con esta app.",
                "Fan-made. Umamusume: Pretty Derby belongs to Cygames, Inc., which has nothing to do with this app.",
            )).size(27.0 * l.esc).color(GRIS)).wrap());
        });
    }

    fn poner_modelo_normal(&mut self, si: bool) {
        if self.guardado.modelo_normal != si {
            self.guardado.modelo_normal = si;
            self.cambiado();
            self.cargar_personaje();
        }
    }

    fn ventana_yt(&mut self, si: bool) {
        match self.abrir_yt() {
            Ok(y) => {
                let _ = y.mandar(&Orden::Mostrar(si));
            }
            Err(e) => self.avisar(format!("{e:#}")),
        }
    }

    fn cambiar_juego(&mut self, juego: &str) {
        match leer_datos(&self.base, juego) {
            Ok(d) if !d.personajes.is_empty() => {
                self.datos = d;
                super::panel_mods::meter(&mut self.datos, &self.mods);
                self.guardado.juego = juego.into();
                if !self.datos.personajes.iter().any(|p| p.id == self.personaje) {
                    self.personaje = self.datos.personajes[0].id;
                }
                self.elegida = 0;
                self.titular();
                self.cargar_personaje();
                self.comentar();
                self.cambiado();
            }
            _ => {
                self.avisar(self.t(
                    "No encuentro esa versión del juego. Si la acabas de instalar: Menú → Buscar novedades en el juego",
                    "That version of the game wasn't found. If you've just installed it: Menu → Look for new content",
                ));
            }
        }
    }

    // ---------------------------------------------------------------- pruebas

    /// Para probar la app sin manos: `--guion archivo`, con líneas "segundo acción dato".
    pub(super) fn guion(&mut self) {
        let ahora = self.ahora();
        if self.guion.is_empty() {
            return;
        }
        if self.inicio == 0.0 {
            self.inicio = ahora;
        }
        if let Some((t, _)) = self.guion.first() {
            let falta = (t - (ahora - self.inicio)).max(0.0);
            self.ctx.request_repaint_after(std::time::Duration::from_secs_f64(falta));
        }
        while self.guion.first().is_some_and(|(t, _)| ahora - self.inicio >= *t) {
            let (_, orden) = self.guion.remove(0);
            let (accion, dato) = orden.split_once(' ').unwrap_or((&orden, ""));
            match accion {
                "panel" => {
                    self.panel = match dato {
                        "pedir" => Some(Panel::Pedir),
                        "historial" => Some(Panel::Historial),
                        "menu" => Some(Panel::Menu),
                        "personajes" => Some(Panel::Personajes),
                        "bailes" => Some(Panel::Bailes),
                        "trajes" => Some(Panel::Trajes),
                        "mods" => Some(Panel::Mods),
                        "amigos" => Some(Panel::Amigos),
                        "extensiones" => {
                            self.ver_extensiones();
                            self.panel
                        }
                        _ => None,
                    }
                }
                "pestana" => {
                    let p = match dato {
                        "juego" => Pestana::Juego,
                        "spotify" => Pestana::Spotify,
                        "pc" => Pestana::Locales,
                        "cola" => Pestana::Cola,
                        "playlists" => Pestana::Playlists,
                        _ => Pestana::YouTube,
                    };
                    self.cambiar_pestana(p);
                }
                "buscar" => {
                    self.textos.insert(self.pestana, dato.into());
                    self.buscar();
                }
                "carpeta" => self.leer_carpeta(dato.into()),
                "pedir" | "ya" => {
                    self.elegida = dato.parse().unwrap_or(0);
                    self.pedir_elegida(accion == "ya");
                }
                "siguiente" => self.siguiente(),
                "anterior" => self.anterior(),
                "pausa" => self.pausar(),
                "ir" => self.ir(dato.parse().unwrap_or(0.0)),
                "volumen" => self.volumen(dato.parse().unwrap_or(0.5)),
                "externo" => {
                    let _ = self.mandos.send(Mando::Alternar);
                }
                "personaje" => {
                    self.guardado.personaje = dato.parse().ok();
                    self.poner_personaje(self.guardado.personaje.unwrap_or(1041));
                }
                "juego" => self.cambiar_juego(dato),
                "idioma" => self.cambiar_idioma(match dato {
                    "en" => Idioma::Ingles,
                    "jp" => Idioma::Japones,
                    _ => Idioma::Espanol,
                }),
                "clic" | "doble" => {
                    // En píxeles de la foto, como todo lo demás.
                    if let Some((x, y)) = dato.split_once(' ') {
                        let p = Lienzo::nuevo(self.ctx.content_rect()).p(x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0));
                        self.toques.push_back(egui::Event::PointerMoved(p));
                        for _ in 0..if accion == "doble" { 2 } else { 1 } {
                            for pressed in [true, false] {
                                self.toques.push_back(egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
                            }
                        }
                    }
                }
                "escribir" => self.toques.push_back(egui::Event::Text(dato.into())),
                "elegir" => self.elegida = dato.parse().unwrap_or(0),
                "medir" => {
                    let m = std::mem::take(&mut self.medida);
                    let r = |mut v: Vec<f32>| {
                        v.sort_by(f32::total_cmp);
                        let en = |k: f32| v.get(((v.len() as f32 * k) as usize).min(v.len().saturating_sub(1))).copied().unwrap_or(0.0);
                        format!("mediana {:.1} p95 {:.1} p99 {:.1} max {:.1}", en(0.5), en(0.95), en(0.99), en(1.0))
                    };
                    println!("MEDIDA {dato}: {} fotogramas | entre {}", m.entre.len(), r(m.entre));
                    for (n, v) in ["lógica", "interfaz", "3D"].iter().zip(m.partes) {
                        println!("    {n}: {}", r(v));
                    }
                }
                "normal" => self.poner_modelo_normal(dato == "si"),
                "traje" => self.poner_traje(if dato == "no" { String::new() } else { dato.into() }),
                "playlist" => self.anadir_playlist(dato),
                "tocar" => self.poner_playlist(super::playlists::Como::de(dato)),
                "bucle" => self.guardado.en_bucle = dato == "si",
                "id" => {
                    self.escribiendo.nombre = dato.to_owned();
                    self.crear_id();
                }
                "amigo" => self.pedir_amistad(&dato),
                "extension" => self.guion_extension(dato),
                "aceptar" => {
                    if let Some(id) = self.amigos.lista.first().map(|a| a.id.clone()) {
                        self.aceptar_amistad(&id);
                    }
                }
                "mandar" => {
                    if let Some(id) = self.amigos.lista.first().map(|a| a.id.clone()) {
                        match (dato.parse(), self.actual.clone()) {
                            (Ok(i), _) => self.mandar_playlist_a(&id, i),
                            (_, Some(c)) => self.mandar_cancion_a(&[id], &c),
                            _ => {}
                        }
                    }
                }
                "quedarse" => self.quedarse_playlist(0),
                "ajenas" => self.guardado.peticiones_ajenas = dato == "si",
                "mod" => {
                    let l: Vec<std::path::PathBuf> = dato.split(';').map(Into::into).collect();
                    self.anadir_mods(move || l);
                }
                "uso" => {
                    let (i, u) = dato.split_once(' ').unwrap_or((&dato, ""));
                    let i: usize = i.parse().unwrap_or(0);
                    if let Some(m) = self.mods.get_mut(i) {
                        use crate::mods::Uso;
                        match u {
                            "personaje" => m.uso = Uso::Personaje,
                            "traje" => m.uso = Uso::Traje,
                            "sustituir" => m.uso = Uso::Sustituir,
                            "si" => m.activo = true,
                            "no" => m.activo = false,
                            u => m.uma = u.parse().unwrap_or(0),
                        }
                        self.mod_cambiado(i);
                    }
                }
                "letra" => {
                    self.guardado.letra = dato != "no";
                    self.guardado.letra_romaji = dato.contains('r');
                    self.guardado.letra_traducida = dato.contains('t');
                }
                "baile" => {
                    let b = dato.parse::<usize>().ok().and_then(|n| self.datos.bailes.get(n.wrapping_sub(1))).map(|b| b.nombre.clone());
                    self.elegir_baile(b);
                }
                "umazed" => {
                    if let Some(c) = self.a_la_vista() {
                        self.umazed(&c);
                    }
                }
                "tamano" => {
                    if let Some((a, b)) = dato.split_once('x') {
                        let v = vec2(a.parse().unwrap_or(584.0), b.parse().unwrap_or(840.0));
                        self.ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(v));
                    }
                }
                "fondo" if dato == "no" => self.quitar_pared(),
                "fondo" => self.poner_pared(dato.into()),
                "completa" => self.pantalla_completa(),
                // Minimizada no hay nada que capturar, y egui revienta si se le pide.
                "captura" if self.ctx.input(|i| i.viewport().minimized == Some(true)) => {
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    println!("captura {dato}: estaba minimizada");
                }
                "captura" => {
                    let ruta = dato.to_owned();
                    self.ctx.request_screenshot(move |i| {
                        let b: Vec<u8> = i.pixels().iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
                        let r = image::save_buffer(&ruta, &b, i.width() as u32, i.height() as u32, image::ExtendedColorType::Rgb8);
                        println!("captura {ruta}: {r:?}");
                    });
                }
                "amigos" => {
                    let l: Vec<_> = self.amigos.lista.iter().map(|a| (&a.nombre, a.estado)).collect();
                    println!("ID {} | {l:?} | recibidas {} | cola {} | playlists {:?}", self.amigos.id(), self.amigos.recibidas.len(), self.guardado.cola.len(), self.guardado.playlists.iter().map(|p| (&p.nombre, p.canciones.len())).collect::<Vec<_>>());
                }
                "estado" => println!(
                    "[{:.1}] {:?} | seg {:.1}/{:.1} pausada={} cargando={} anuncio={} | vol web {} | cola {} | baile {} | personaje {} llega={} | ext {:?} | aviso {:?} | id {} | de {:?}",
                    ahora - self.inicio,
                    self.a_la_vista().map(|c| (c.titulo, c.artista, c.fuente)),
                    self.tiempos().0,
                    self.tiempos().1,
                    self.pausada,
                    self.cargando,
                    self.anuncio,
                    self.yt_volumen,
                    self.guardado.cola.len(),
                    self.danza.clip(),
                    self.personaje,
                    self.llega.is_some(),
                    self.externo.as_ref().map(|e| (&e.app, &e.titulo, e.sonando, e.segundo, e.portada.is_some())),
                    self.aviso.as_ref().map(|a| &a.0),
                    self.amigos.id(),
                    self.a_la_vista().and_then(|c| c.de),
                ),
                "salir" => self.ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                otra => println!("no conozco «{otra}»"),
            }
        }
    }
}

