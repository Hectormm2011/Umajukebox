//! Faldas, melenas y colas de los modelos normales. Los bailes solo mueven el cuerpo: la tela cuelga de
//! muelles, con los datos que trae el juego para cada traje, y la falda se abre cuando la empuja una pierna.

use crate::modelo::{Malla, Nodo};
use glam::{Mat4, Quat, Vec3};
use serde::Deserialize;

/// Lo que guarda extraer_modelos.py en cada .glb: una pieza por cada parte (cuerpo, cabeza y cola).
#[derive(Deserialize)]
pub struct Pieza {
    choques: Vec<ChoqueLeido>,
    cadenas: Vec<Vec<HuesoLeido>>,
}

#[derive(Deserialize)]
struct ChoqueLeido {
    nombre: String,
    hueso: String,
    a: [f32; 3],
    b: [f32; 3],
    radio: f32,
    dentro: bool,
}

#[derive(Deserialize)]
struct HuesoLeido {
    hueso: String,
    rigidez: f32,
    freno: f32,
    peso: f32,
    radio: f32,
    giro: f32,
    choques: Vec<String>,
}

struct Choque {
    nodo: usize,
    a: Vec3,
    b: Vec3,
    radio: f32,
    dentro: bool,
}

struct Hueso {
    nodo: usize,
    /// Hasta dónde llega, visto desde el propio hueso.
    punta: Vec3,
    rigidez: f32,
    freno: f32,
    peso: f32,
    radio: f32,
    giro: f32,
    choques: Vec<usize>,
    /// Los de una falda: hacia dónde queda «fuera», visto desde la cadera, la mitad de lo que le separa
    /// de la tira de al lado y lo que ya tenía que abrirse estando quieta.
    falda: Option<(Vec3, f32, f32)>,
}

/// Un trozo de pierna: del hueso `de` al `a`, con su grosor medido en la malla.
struct Pierna {
    de: usize,
    a: usize,
    grosor: [f32; TROZOS],
}

const TROZOS: usize = 6;
const MAS_ABIERTA: f32 = 1.95;

pub struct Tela {
    huesos: Vec<Hueso>,
    choques: Vec<Choque>,
    piernas: Vec<Pierna>,
    cadera: usize,
    /// Los que cuelgan de la tela y hay que recolocar después, padres primero.
    colgados: Vec<usize>,
    es_hueso: Vec<Option<usize>>,
}

/// Dónde está cada punta, a qué velocidad va y cuánto está abierta.
#[derive(Default)]
pub struct Vaiven(Vec<(Vec3, Vec3, f32)>);

impl Tela {
    pub fn nueva(piezas: Vec<Pieza>, nodos: &[Nodo], orden: &[usize], mallas: &[Malla], quieto: &[Mat4], pieles: &[(Vec<usize>, Vec<Mat4>)]) -> Option<Self> {
        let nodo = |n: &str| nodos.iter().position(|x| x.nombre == n);
        let cadera = nodo("Hip")?;
        let (mut huesos, mut choques) = (Vec::<Hueso>::new(), Vec::new());
        for p in piezas {
            let base = choques.len();
            let nombres: Vec<String> = p.choques.iter().map(|c| c.nombre.clone()).collect();
            // Los de huesos que este modelo no tiene se quedan sin efecto, para no descolocar los números.
            choques.extend(p.choques.into_iter().map(|c| match nodo(&c.hueso) {
                Some(n) => Choque { nodo: n, a: c.a.into(), b: c.b.into(), radio: c.radio, dentro: c.dentro },
                None => Choque { nodo: cadera, a: Vec3::ZERO, b: Vec3::ZERO, radio: 0.0, dentro: false },
            }));
            for cadena in p.cadenas {
                let ids: Vec<usize> = cadena.iter().map_while(|h| nodo(&h.hueso)).collect();
                let Some(&raiz) = ids.first() else { continue };
                // Algunas cuelgan de un hueso intermedio, «Tp_…».
                let mut de = nodos[raiz].padre;
                while let Some(x) = de.filter(|&x| nodos[x].nombre.starts_with("Tp_")) {
                    de = nodos[x].padre;
                }
                let de_la_cadera = de.is_some_and(|x| matches!(nodos[x].nombre.as_str(), "Hip" | "Waist"));
                let ultimo = quieto[*ids.last().unwrap()].w_axis.truncate();
                let raiz_en = quieto[raiz].w_axis.truncate();
                let cae = ultimo.y - raiz_en.y < -0.6 * (ultimo - raiz_en).length() || ids.len() == 1;
                let falda = (de_la_cadera && cae && !cadena[0].hueso.contains("Tail")).then(|| {
                    let c = quieto[cadera];
                    let mut v = ultimo - c.w_axis.truncate();
                    v.y = 0.0;
                    c.inverse().transform_vector3(v.normalize_or(Vec3::Z)).normalize()
                });
                for (k, h) in cadena.iter().take(ids.len()).enumerate() {
                    let n = &nodos[ids[k]];
                    // El último no tiene otro detrás: se le supone tan largo como el anterior.
                    let punta = match ids.get(k + 1) {
                        Some(&s) if nodos[s].padre == Some(ids[k]) => nodos[s].t,
                        _ if k > 0 => n.r.inverse() * n.t,
                        _ => n.r.inverse() * n.t.normalize_or(Vec3::NEG_Y) * 0.06,
                    };
                    if punta.length() < 1e-4 {
                        continue;
                    }
                    huesos.push(Hueso {
                        nodo: ids[k],
                        punta,
                        rigidez: (h.rigidez * 6.0).clamp(120.0, 1800.0),
                        freno: (h.freno / 700.0).clamp(0.3, 1.1),
                        peso: h.peso * 0.0098,
                        radio: h.radio,
                        giro: h.giro.clamp(5.0, 80.0).to_radians(),
                        choques: h.choques.iter().filter_map(|c| nombres.iter().position(|x| x == c)).map(|i| i + base).collect(),
                        falda: falda.map(|f| (f, 0.05, 0.0)),
                    });
                }
            }
        }
        if huesos.is_empty() {
            return None;
        }
        // De arriba abajo: cada uno parte de cómo ha quedado el anterior.
        let puesto = |n: usize| orden.iter().position(|&o| o == n);
        huesos.sort_by_key(|h| puesto(h.nodo));
        huesos.dedup_by_key(|h| h.nodo);
        let mut es_hueso = vec![None; nodos.len()];
        for (i, h) in huesos.iter().enumerate() {
            es_hueso[h.nodo] = Some(i);
        }
        let mut colgados = vec![];
        for &n in orden {
            if es_hueso[n].is_some() || nodos[n].padre.is_some_and(|p| colgados.contains(&p)) {
                colgados.push(n);
            }
        }
        // Lo separadas que están las tiras de falda a la altura de sus puntas.
        let puntas: Vec<Vec3> = huesos.iter().map(|h| quieto[h.nodo].transform_point3(h.punta)).collect();
        for i in 0..huesos.len() {
            if huesos[i].falda.is_none() {
                continue;
            }
            let cerca = (0..huesos.len())
                .filter(|&j| huesos[j].falda.is_some_and(|f| f.0.dot(huesos[i].falda.unwrap().0) < 0.995))
                .map(|j| puntas[i].distance(puntas[j]))
                .fold(0.16, f32::min);
            huesos[i].falda.as_mut().unwrap().1 = (cerca * 0.5).max(0.02);
        }
        let mut piernas = vec![];
        for (de, a) in [("Thigh_L", "Knee_L"), ("Knee_L", "Ankle_L"), ("Thigh_R", "Knee_R"), ("Knee_R", "Ankle_R")] {
            if let (Some(de), Some(a)) = (nodo(de), nodo(a)) {
                piernas.push(Pierna { de, a, grosor: grosor(de, a, mallas, quieto, pieles) });
            }
        }
        let mut t = Self { huesos, choques, piernas, cadera, colgados, es_hueso };
        for i in 0..t.huesos.len() {
            if t.huesos[i].falda.is_some() {
                let en = quieto[t.huesos[i].nodo].w_axis.truncate();
                let hacia = puntas[i] - en;
                let abre = t.apertura(i, en, hacia, quieto, 1.0);
                t.huesos[i].falda.as_mut().unwrap().2 = abre.max(0.0);
            }
        }
        Some(t)
    }

    /// Cuánto tiene que girar hacia fuera una tira de falda para que las piernas queden dentro.
    fn apertura(&self, i: usize, en: Vec3, hacia: Vec3, global: &[Mat4], escala: f32) -> f32 {
        let h = &self.huesos[i];
        let Some((fuera, ancho, de_serie)) = h.falda else { return 0.0 };
        let largo = hacia.length();
        let abajo = hacia / largo;
        let fuera = global[self.cadera].transform_vector3(fuera);
        let fuera = (fuera - abajo * fuera.dot(abajo)).normalize_or_zero();
        let lado = abajo.cross(fuera);
        let mut mas: f32 = 0.0;
        for p in &self.piernas {
            let (a, b) = (global[p.de].w_axis.truncate(), global[p.a].w_axis.truncate());
            for k in 0..=2 * TROZOS {
                let t = k as f32 / (2 * TROZOS) as f32;
                let v = a.lerp(b, t) - en;
                let r = (p.grosor[((t * TROZOS as f32) as usize).min(TROZOS - 1)] + h.radio * 0.5) * escala;
                let de_lado = (v.dot(lado).abs() - ancho * escala).max(0.0);
                if de_lado >= r {
                    continue;
                }
                let entero = r;
                let r = (r * r - de_lado * de_lado).sqrt();
                let (x, y) = (v.dot(abajo), v.dot(fuera));
                let lejos = x.hypot(y).max(1e-5);
                if lejos - r >= largo {
                    continue;
                }
                let margen = if lejos * lejos - r * r <= largo * largo {
                    (r / lejos).min(1.0).asin()
                } else {
                    ((largo * largo + lejos * lejos - r * r) / (2.0 * largo * lejos)).clamp(-1.0, 1.0).acos()
                };
                let angulo = y.atan2(x);
                // Al entrar y salir de su alcance, poco a poco: si no, la tira iría a saltos.
                let entra = |v: f32| v.clamp(0.0, 1.0);
                let cuenta = entra((largo + r - lejos) / (0.4 * largo)) * entra(r / (0.5 * entero)) * entra(lejos / (0.6 * r)) * entra((2.7 - angulo) / 0.6);
                mas = mas.max((angulo + margen).min(MAS_ABIERTA) * cuenta);
            }
        }
        (mas - de_serie).clamp(0.0, MAS_ABIERTA)
    }

    /// Mueve la tela `dt` segundos y recoloca en `global` todo lo que cuelga de ella.
    pub fn mover(&self, v: &mut Vaiven, nodos: &[Nodo], local: &[(Vec3, Quat, Vec3)], global: &mut [Mat4], dt: f32) {
        let escala = global[self.cadera].x_axis.truncate().length();
        let de_nuevas = v.0.len() != self.huesos.len();
        if de_nuevas {
            v.0 = vec![(Vec3::ZERO, Vec3::ZERO, 0.0); self.huesos.len()];
        }
        // Al empezar se deja asentar, para que no se la vea caer.
        let (pasos, dt) = if de_nuevas { (40, 1.0 / 60.0) } else { let n = (dt * 60.0).ceil().clamp(1.0, 5.0); (n as usize, (dt / n).min(1.0 / 60.0)) };
        for paso in 0..pasos {
            for &n in &self.colgados {
                let (t, r, s) = local[n];
                let padre = nodos[n].padre.map_or(Mat4::IDENTITY, |p| global[p]);
                let m = padre * Mat4::from_scale_rotation_translation(s, r, t);
                global[n] = m;
                let Some(i) = self.es_hueso[n] else { continue };
                let h = &self.huesos[i];
                let en = m.w_axis.truncate();
                let hacia = m.transform_vector3(h.punta);
                let largo = hacia.length();
                let (mut punta, mut vel, abria) = v.0[i];
                let abre = self.apertura(i, en, hacia, global, escala);
                let abre = if de_nuevas { abre } else { abre.clamp(abria - 8.0 * dt, abria + 16.0 * dt) };
                let abierta = if abre > 0.0 { self.girada(i, hacia, abre, global) } else { hacia };
                if de_nuevas && paso == 0 || punta.distance(en) > largo * 4.0 {
                    (punta, vel) = (en + abierta, Vec3::ZERO);
                }
                let antes = punta;
                vel += ((en + abierta - punta) * h.rigidez + Vec3::NEG_Y * h.peso * escala) * dt;
                vel *= (-2.0 * h.freno * h.rigidez.sqrt() * dt).exp();
                punta += vel * dt;
                let mut toca = false;
                for &c in &h.choques {
                    let c = &self.choques[c];
                    if c.radio <= 0.0 {
                        continue;
                    }
                    let (a, b) = (global[c.nodo].transform_point3(c.a), global[c.nodo].transform_point3(c.b));
                    let ab = b - a;
                    let k = if ab.length_squared() > 1e-10 { ((punta - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
                    let centro = a + ab * k;
                    let d = punta - centro;
                    let r = (c.radio + h.radio) * escala;
                    if d.length() > 1e-6 && (d.length() < r) != c.dentro {
                        punta = centro + d.normalize() * r;
                        toca = true;
                    }
                }
                let mut nueva = (punta - en).normalize_or(hacia / largo) * largo;
                // Ni más torcida de lo que deja el juego ni, si es falda, por dentro de la pierna.
                let base = abierta / largo;
                let torcida = base.angle_between(nueva);
                if torcida > h.giro {
                    nueva = Quat::IDENTITY.slerp(Quat::from_rotation_arc(base, nueva / largo), h.giro / torcida) * abierta;
                }
                if abre > 0.0 {
                    let fuera = self.hacia_fuera(i, base, global);
                    let falta = nueva.dot(fuera);
                    if falta < 0.0 {
                        nueva = (nueva - fuera * falta).normalize_or(base) * largo;
                    }
                }
                punta = en + nueva;
                v.0[i] = (punta, ((punta - antes) / dt).clamp_length_max(6.0) * if toca { 0.4 } else { 1.0 }, abre);
                let giro = Quat::from_rotation_arc(hacia / largo, nueva / largo);
                global[n] = Mat4::from_translation(en) * Mat4::from_quat(giro) * Mat4::from_translation(-en) * m;
            }
        }
    }

    fn hacia_fuera(&self, i: usize, abajo: Vec3, global: &[Mat4]) -> Vec3 {
        let f = global[self.cadera].transform_vector3(self.huesos[i].falda.map_or(Vec3::Z, |f| f.0));
        (f - abajo * f.dot(abajo)).normalize_or_zero()
    }

    fn girada(&self, i: usize, hacia: Vec3, angulo: f32, global: &[Mat4]) -> Vec3 {
        let abajo = hacia.normalize();
        let eje = abajo.cross(self.hacia_fuera(i, abajo, global));
        if eje.length_squared() < 0.5 { hacia } else { Quat::from_axis_angle(eje.normalize(), angulo) * hacia }
    }
}

/// El grosor de un trozo de pierna, medido en los vértices que mueve ese hueso.
fn grosor(de: usize, a: usize, mallas: &[Malla], quieto: &[Mat4], pieles: &[(Vec<usize>, Vec<Mat4>)]) -> [f32; TROZOS] {
    let (p, q) = (quieto[de].w_axis.truncate(), quieto[a].w_axis.truncate());
    let mut medidas = vec![vec![]; TROZOS];
    for m in mallas {
        let Some(piel) = m.piel else { continue };
        let Some(h) = pieles[piel].0.iter().position(|&x| x == de) else { continue };
        let puesto = quieto[de] * pieles[piel].1[h];
        for v in 0..m.pos.len().min(m.huesos.len()) {
            if (0..4).any(|k| m.huesos[v][k] as usize == h && m.pesos[v][k] > 0.6) {
                let x = puesto.transform_point3(m.pos[v]);
                let t = (x - p).dot(q - p) / (q - p).length_squared();
                if (0.0..1.0).contains(&t) {
                    medidas[(t * TROZOS as f32) as usize].push(x.distance(p.lerp(q, t)));
                }
            }
        }
    }
    let mut r = [0.0; TROZOS];
    for (r, m) in r.iter_mut().zip(&mut medidas) {
        m.sort_by(f32::total_cmp);
        *r = m.get(m.len() * 9 / 10).copied().unwrap_or(0.06).clamp(0.03, 0.16);
    }
    r
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::modelo::{Capa, Modelo};
    use std::path::Path;

    /// Cuánto de la tira más hundida queda dentro de la pierna, en metros del modelo.
    fn hundida(t: &Tela, g: &[Mat4], escala: f32) -> (f32, usize) {
        let mut peor = (0.0f32, 0);
        for h in t.huesos.iter().filter(|h| h.falda.is_some_and(|f| f.2 == 0.0)) {
            let (a, b) = (g[h.nodo].w_axis.truncate(), g[h.nodo].transform_point3(h.punta));
            let fuera = g[t.cadera].transform_vector3(h.falda.unwrap().0).normalize();
            for p in &t.piernas {
                let (c, d) = (g[p.de].w_axis.truncate(), g[p.a].w_axis.truncate());
                for k in 0..=24 {
                    let u = k as f32 / 24.0;
                    let r = p.grosor[((u * TROZOS as f32) as usize).min(TROZOS - 1)] * escala;
                    let q = c.lerp(d, u);
                    // La raíz va pegada al cuerpo: cuenta de la mitad para abajo.
                    let x = a.lerp(b, 0.5 + 0.5 * ((q - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0));
                    if x.distance(q) < r && (x - q).dot(fuera) < r {
                        let cuanto = (r - x.distance(q)) / escala;
                        if cuanto > peor.0 {
                            peor = (cuanto, h.nodo);
                        }
                    }
                }
            }
        }
        peor
    }

    #[test]
    #[ignore = "necesita los modelos sacados del juego"]
    fn todas_las_faldas() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("modelos/jp/jukebox");
        let mut fichas: Vec<_> = std::fs::read_dir(base.join("normales")).unwrap().map(|e| e.unwrap().path()).collect();
        fichas.sort();
        let uno_de = std::env::var("UNO_DE").ok().and_then(|x| x.parse().ok()).unwrap_or(1);
        let fichas: Vec<_> = fichas.into_iter().step_by(uno_de).filter(|f| std::env::var("SOLO").is_ok_and(|s| s.split(' ').any(|x| f.file_stem().unwrap() == x)) || std::env::var("SOLO").is_err()).collect();
        let siguiente = std::sync::atomic::AtomicUsize::new(0);
        let lineas = std::sync::Mutex::new(vec![]);
        std::thread::scope(|s| {
            for _ in 0..6 {
                s.spawn(|| loop {
                    let Some(f) = fichas.get(siguiente.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) else { break };
                    let nombre = f.file_stem().unwrap().to_string_lossy().into_owned();
                    let mut m = Modelo::cargar(f).unwrap();
                    let chibi = base.join(format!("chibis/{}.glb", &nombre[..4]));
                    m.bailar_como_chibi(Modelo::cargar(&if chibi.exists() { chibi } else { base.join("chibis/1001.glb") }).unwrap());
                    let Some(t) = m.tela() else { lineas.lock().unwrap().push((0.0, 0.0, 0.0, format!("{nombre} SIN TELA"))); continue };
                    let mut clips: Vec<_> = m.animaciones.iter().filter(|(n, _)| n.ends_with("_bucle")).map(|(n, a)| (n.clone(), a.duracion)).collect();
                    clips.sort_by(|a, b| a.0.cmp(&b.0));
                    let (mut peor, mut donde, mut mal, mut total, mut tiembla, mut rigida) = (0.0, String::new(), 0, 0, 0.0f32, 0);
                    let mut quien = String::new();
                    for (clip, dura) in &clips {
                        let mut v = Vaiven::default();
                        let mut antes: Vec<Vec<Vec3>> = vec![];
                        for k in 0..(dura.min(6.0) * 72.0) as usize {
                            let capa = || [Capa { nombre: clip, tiempo: k as f32 / 72.0, peso: 1.0 }];
                            let g = m.postura_con_tela(&capa(), &mut v, 1.0 / 72.0);
                            let escala = g[t.cadera].x_axis.truncate().length();
                            // El control: lo mismo sin mover la tela.
                            rigida += (hundida(t, &m.postura(&capa()), escala).0 > 0.015) as usize;
                            assert!(g.iter().all(|x| x.is_finite()), "{nombre} {clip}: se ha ido al infinito");
                            let (h, cual) = hundida(t, &g, escala);
                            total += 1;
                            mal += (h > 0.015) as usize;
                            if h > peor {
                                (peor, donde) = (h, format!("{} en {clip} a los {:.1} s", m.nodos[cual].nombre, k as f32 / 72.0));
                            }
                            // Temblar es ir y venir de un fotograma al siguiente.
                            let ahora: Vec<Vec3> = v.0.iter().map(|x| x.0).collect();
                            if let [.., a, b] = &antes[..] {
                                for i in 0..ahora.len() {
                                    let (x, y) = (b[i] - a[i], ahora[i] - b[i]);
                                    if x.dot(y) < 0.0 {
                                        let cuanto = x.length().min(y.length()) / escala;
                                        if cuanto > tiembla {
                                            (tiembla, quien) = (cuanto, format!("{} en {clip} {k}", m.nodos[t.huesos[i].nodo].nombre));
                                        }
                                    }
                                }
                            }
                            antes.push(ahora);
                        }
                    }
                    lineas.lock().unwrap().push((mal as f32 / total.max(1) as f32, peor, tiembla, format!("{nombre} (rígida {:.1} %, {} tiras medidas) {donde} | {quien}", 100.0 * rigida as f32 / total.max(1) as f32, t.huesos.iter().filter(|h| h.falda.is_some_and(|f| f.2 == 0.0)).count())));
                });
            }
        });
        let mut l = lineas.into_inner().unwrap();
        l.sort_by(|a, b| b.0.total_cmp(&a.0));
        println!("{} modelos; con alguna tira hundida más de 1,5 cm en más del 1 % del baile: {}", l.len(), l.iter().filter(|x| x.0 > 0.01).count());
        for x in l.iter().take(20) {
            println!("  {:5.1} %  peor {:.3}  tiembla {:.4}  {}", x.0 * 100.0, x.1, x.2, x.3);
        }
        l.sort_by(|a, b| b.2.total_cmp(&a.2));
        println!("los que más tiemblan:");
        for x in l.iter().take(12) {
            println!("  {:.4}  {}", x.2, x.3);
        }
    }
}
