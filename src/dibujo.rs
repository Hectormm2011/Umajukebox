//! Piezas con el aspecto del juego, colocadas con las medidas de la foto (1390 × 2000).

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

pub const FOTO: Vec2 = vec2(1390.0, 2000.0);
pub const VERDE: Color32 = Color32::from_rgb(118, 200, 12);
pub const MARRON: Color32 = Color32::from_rgb(121, 64, 22);
pub const ROSA: Color32 = Color32::from_rgb(255, 98, 158);

#[derive(Clone, Copy)]
pub struct Lienzo {
    origen: Pos2,
    pub esc: f32,
}

impl Lienzo {
    pub fn nuevo(zona: Rect) -> Self {
        let esc = (zona.width() / FOTO.x).min(zona.height() / FOTO.y);
        Self { origen: zona.center() - FOTO * esc / 2.0, esc }
    }
    pub fn p(&self, x: f32, y: f32) -> Pos2 {
        self.origen + vec2(x, y) * self.esc
    }
    pub fn r(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(self.p(x0, y0), self.p(x1, y1))
    }
    pub fn radio(&self, r: f32) -> CornerRadius {
        CornerRadius::same((r * self.esc).round().clamp(0.0, 255.0) as u8)
    }
    pub fn letra(&self, alto: f32) -> FontId {
        FontId::proportional((alto * self.esc).max(5.0))
    }
}

/// Dos flechas que se cruzan. Con `esc` a 1 ocupa unos 42 x 32.
pub fn aleatorio(p: &egui::Painter, c: egui::Pos2, esc: f32, color: Color32) {
    for s in [1.0, -1.0] {
        let q = |x: f32, y: f32| c + egui::vec2(x, y * s) * esc;
        p.add(egui::Shape::line(vec![q(-20.0, -10.0), q(-11.0, -10.0), q(3.0, 10.0), q(11.0, 10.0)], egui::Stroke::new(5.5 * esc, color)));
        p.add(egui::Shape::convex_polygon(vec![q(10.0, 1.5), q(21.0, 10.0), q(10.0, 18.5)], color, egui::Stroke::NONE));
    }
}

pub fn mezclar(a: Color32, b: Color32, k: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round() as u8;
    Color32::from_rgba_premultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
}

/// Texto en una línea: se encoge un poco si no cabe y, si aun así no, acaba en "…".
pub fn texto(ui: &Ui, donde: Pos2, ancla: Align2, s: &str, letra: FontId, color: Color32, ancho: f32) -> Rect {
    let p = ui.painter();
    let mut letra = letra;
    let natural = p.layout_no_wrap(s.to_owned(), letra.clone(), color).size().x;
    if natural > ancho {
        letra.size *= (ancho / natural).max(0.82);
    }
    let mut t = egui::text::LayoutJob::simple(s.to_owned(), letra, color, ancho);
    t.wrap = egui::text::TextWrapping::truncate_at_width(ancho);
    let g = p.layout_job(t);
    let r = ancla.anchor_size(donde, g.size());
    p.galley(r.min, g, color);
    r
}

/// Letras con borde blanco, como los marcadores de arriba.
pub fn texto_con_borde(ui: &Ui, donde: Pos2, ancla: Align2, s: &str, letra: FontId, color: Color32, borde: Color32, grosor: f32) {
    for i in 0..12 {
        let a = i as f32 * std::f32::consts::TAU / 12.0;
        ui.painter().text(donde + vec2(a.cos(), a.sin()) * grosor, ancla, s, letra.clone(), borde);
    }
    ui.painter().text(donde, ancla, s, letra, color);
}

pub enum Forma {
    Recta,
    Flecha,
}

/// El botón del pulgar: verde "Umazing!" y, una vez dado, rosa "Umazed!". Medidas del dibujo original, de 738 × 288.
pub fn boton_umazing(ui: &Ui, r: Rect, dado: bool) -> Response {
    let resp = ui.interact(r, ui.scope_id().with("umazing"), Sense::click());
    let resp = if dado { resp } else { resp.on_hover_cursor(egui::CursorIcon::PointingHand) };
    let e = r.width() / 723.0;
    let hundido = dado || resp.is_pointer_button_down_on();
    let origen = r.min - vec2(7.0, 7.0) * e + vec2(0.0, if hundido { 8.0 * e } else { 0.0 });
    let q = |x: f32, y: f32| origen + vec2(x, y) * e;
    let luz = if resp.hovered() && !dado { 0.18 } else { 0.0 };
    let c = |r, g, b| mezclar(Color32::from_rgb(r, g, b), Color32::WHITE, luz);
    let (canto, borde, medio, claro, filo) = if dado {
        (c(176, 34, 96), c(222, 52, 124), c(255, 84, 152), c(255, 150, 194), c(255, 196, 220))
    } else {
        (c(30, 122, 22), c(42, 160, 28), c(72, 206, 24), c(178, 240, 8), c(206, 250, 96))
    };
    let p = ui.painter();
    let radio = |x: f32| CornerRadius::same((x * e).round() as u8);
    let caja = |x0, y0, x1, y1| Rect::from_min_max(q(x0, y0), q(x1, y1));

    p.rect_filled(caja(7.0, 30.0, 730.0, if hundido { 274.0 } else { 282.0 }), radio(54.0), canto);
    p.rect_filled(caja(7.0, 7.0, 730.0, 264.0), radio(54.0), borde);
    // Más claro en las esquinas de arriba a la izquierda y de abajo a la derecha.
    let dentro = caja(15.0, 14.0, 722.0, 256.0);
    let mut m = egui::Mesh::default();
    m.colored_vertex(dentro.center(), medio);
    let k = 46.0 * e;
    let lados = dentro.shrink(k);
    let centros = [lados.right_bottom(), lados.left_bottom(), lados.left_top(), lados.right_top()];
    let mut contorno = vec![];
    for (i, centro) in centros.iter().enumerate() {
        for j in 0..=8 {
            let a = (i as f32 + j as f32 / 8.0) * std::f32::consts::FRAC_PI_2;
            contorno.push(*centro + vec2(a.cos(), a.sin()) * k);
        }
    }
    for v in &contorno {
        let u = (*v - dentro.min) / dentro.size();
        m.colored_vertex(*v, mezclar(medio, claro, ((u.x + u.y - 1.0).abs() * 1.05).min(1.0)));
    }
    let n = contorno.len() as u32;
    for i in 0..n {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(Shape::mesh(m));
    // Las facetas: una sombra arriba y un brillo abajo a la derecha.
    for (puntos, color) in [
        ([(318.0, 15.0), (640.0, 15.0), (425.0, 102.0)], Color32::from_black_alpha(14)),
        ([(425.0, 102.0), (706.0, 246.0), (276.0, 255.0)], Color32::from_black_alpha(10)),
        ([(425.0, 102.0), (640.0, 15.0), (706.0, 246.0)], Color32::from_white_alpha(20)),
    ] {
        p.add(Shape::convex_polygon(puntos.iter().map(|&(x, y)| q(x, y)).collect(), color, Stroke::NONE));
    }
    p.add(Shape::closed_line(contorno, Stroke::new(4.0 * e, filo)));

    // La mano: primero todo un poco más gordo en marrón y encima la piel, para que quede un solo contorno.
    p.rect(caja(33.0, 107.0, 100.0, 205.0), radio(18.0), Color32::from_rgb(112, 94, 228), Stroke::new(7.0 * e, Color32::from_rgb(78, 58, 188)), StrokeKind::Middle);
    for (gordo, color) in [(6.0, Color32::from_rgb(164, 88, 28)), (0.0, Color32::from_rgb(255, 230, 164))] {
        p.rect_filled(caja(82.0 - gordo, 101.0 - gordo, 164.0 + gordo, 204.0 + gordo), radio(20.0 + gordo), color);
        for (x, y) in [(162.0, 116.0), (165.0, 140.0), (161.0, 164.0), (153.0, 187.0)] {
            p.circle_filled(q(x, y), (15.0 + gordo) * e, color);
        }
        // El pulgar, de la base a la punta.
        for i in 0..=14 {
            let t = i as f32 / 14.0;
            p.circle_filled(q(100.0 + 8.0 * t, 122.0 - 66.0 * t), (19.0 - 5.0 * t + gordo) * e, color);
        }
    }
    // El destello.
    for (alto, ancho, color) in [(42.0, 33.0, Color32::from_rgb(248, 118, 26)), (28.0, 21.0, Color32::from_rgb(255, 236, 44))] {
        let mut m = egui::Mesh::default();
        m.colored_vertex(q(194.0, 50.0), color);
        for i in 0..32 {
            // Un astroide algo hinchado: cuatro puntas con los lados hacia dentro.
            let (s, c) = (i as f32 / 32.0 * std::f32::consts::TAU).sin_cos();
            m.colored_vertex(q(194.0 + ancho * c.abs().powf(2.2).copysign(c), 50.0 + alto * s.abs().powf(2.2).copysign(s)), color);
            m.add_triangle(0, 1 + i, 1 + (i + 1) % 32);
        }
        p.add(Shape::mesh(m));
    }

    let s = if dado { "Umazed!" } else { "Umazing!" };
    let mut letra = FontId::proportional(118.0 * e);
    letra.size *= (452.0 * e / p.layout_no_wrap(s.into(), letra.clone(), canto).size().x).min(1.0);
    p.text(q(455.0, 141.0), Align2::CENTER_CENTER, s, letra.clone(), canto.gamma_multiply(0.75));
    p.text(q(455.0, 136.0), Align2::CENTER_CENTER, s, letra, Color32::from_rgb(255, 253, 232));
    resp
}

/// Botón con sombra, relieve y el brillo en diagonal. Devuelve también dónde va el texto.
pub fn boton(ui: &Ui, l: &Lienzo, id: &str, r: Rect, color: Color32, radio: f32, forma: Forma) -> (Response, Rect) {
    let resp = ui.interact(r, ui.scope_id().with(id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let hundido = resp.is_pointer_button_down_on();
    let r = if hundido { r.translate(vec2(0.0, 5.0 * l.esc)) } else { r };
    let color = if resp.hovered() { mezclar(color, Color32::WHITE, 0.18) } else { color };
    let claro = color.r() as u32 + color.g() as u32 + color.b() as u32 > 690;
    let canto = if claro { Color32::from_rgb(112, 108, 140) } else { mezclar(color, Color32::BLACK, 0.32) };
    let p = ui.painter();
    let cuerpo = |r: Rect, c: Color32, borde: Stroke| match forma {
        Forma::Recta => Shape::Rect(egui::epaint::RectShape::new(r, l.radio(radio), c, borde, StrokeKind::Outside)),
        Forma::Flecha => {
            let e = r.width() * 0.17;
            let k = radio * l.esc * 0.4;
            Shape::convex_polygon(
                vec![
                    pos2(r.left() + e, r.top()),
                    pos2(r.right() - k, r.top()),
                    pos2(r.right(), r.top() + k),
                    pos2(r.right(), r.bottom() - k),
                    pos2(r.right() - k, r.bottom()),
                    pos2(r.left() + e, r.bottom()),
                    pos2(r.left() + k * 0.3, r.center().y + k * 0.5),
                    pos2(r.left() + k * 0.3, r.center().y - k * 0.5),
                ],
                c,
                borde,
            )
        }
    };
    if !hundido {
        p.add(cuerpo(r.translate(vec2(0.0, 6.0 * l.esc)), canto, Stroke::NONE));
    }
    p.add(cuerpo(r, color, Stroke::new(2.0 * l.esc, canto)));
    // Brillo: una franja en diagonal en la mitad derecha.
    let brillo = if claro { Color32::from_black_alpha(9) } else { Color32::from_white_alpha(34) };
    let (x, d) = (r.left() + r.width() * 0.56, r.height() * 0.55);
    let m = 3.0 * l.esc;
    p.add(Shape::convex_polygon(
        vec![pos2(x + d, r.top() + m), pos2(r.right() - m * 3.0, r.top() + m), pos2(r.right() - m * 3.0, r.bottom() - m), pos2(x, r.bottom() - m)],
        brillo,
        Stroke::NONE,
    ));
    (resp, r)
}

pub fn interruptor(ui: &Ui, l: &Lienzo, id: &str, r: Rect, valor: bool) -> bool {
    let resp = ui.interact(r, ui.scope_id().with(id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let k = ui.ctx().animate_bool(resp.id, valor);
    let fondo = mezclar(Color32::from_rgb(130, 130, 136), VERDE, k);
    let c = r.height() / 2.0;
    ui.painter().rect_filled(r, l.radio(60.0), fondo);
    let (x, s) = if valor { (r.left() + (r.width() - 2.0 * c) / 2.0 + c * 0.25, "ON") } else { (r.right() - (r.width() - 2.0 * c) / 2.0 - c * 0.25, "OFF") };
    ui.painter().text(pos2(x, r.center().y), Align2::CENTER_CENTER, s, FontId::proportional(r.height() * 0.56), Color32::WHITE);
    let bola = pos2(r.left() + c + (r.width() - 2.0 * c) * k, r.center().y);
    ui.painter().circle(bola, c - 1.0, Color32::from_rgb(244, 244, 246), Stroke::new(1.5, Color32::from_rgb(150, 150, 158)));
    resp.clicked()
}

/// Paralelogramo blanco de los marcadores.
pub fn placa(ui: &Ui, l: &Lienzo, x0: f32, y0: f32, x1: f32, y1: f32) {
    let s = (y1 - y0) * 0.28;
    let v = vec![l.p(x0 + s, y0), l.p(x1 + s, y0), l.p(x1, y1), l.p(x0, y1)];
    ui.painter().add(Shape::convex_polygon(v, Color32::from_white_alpha(238), Stroke::NONE));
}
