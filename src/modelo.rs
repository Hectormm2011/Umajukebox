//! Lee los .glb de `modelos/` y calcula la postura de los personajes.

use crate::tela::{Pieza, Tela, Vaiven};
use anyhow::{Context, Result};
use glam::{Mat4, Quat, Vec3, Vec4};
use std::{collections::HashMap, path::Path};

pub struct Nodo {
    pub nombre: String,
    pub(crate) padre: Option<usize>,
    pub(crate) t: Vec3,
    pub(crate) r: Quat,
    pub(crate) s: Vec3,
}

pub struct Malla {
    pub nodo: usize,
    pub(crate) piel: Option<usize>,
    pub(crate) pos: Vec<Vec3>,
    nor: Vec<Vec3>,
    /// Cuánto contorno lleva cada vértice, de 0 a 1: alrededor de la boca, por ejemplo, ninguno.
    contorno: Vec<f32>,
    uv: Vec<[f32; 2]>,
    pub(crate) huesos: Vec<[u16; 4]>,
    pub(crate) pesos: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub imagen: Option<usize>,
    pub mezcla: bool,
}

impl Malla {
    pub fn con_piel(&self) -> bool {
        self.piel.is_some()
    }
}

pub struct Imagen {
    pub ancho: u32,
    pub alto: u32,
    /// Qué hay fuera de sus bordes, como lo dice OpenGL: se repite, en espejo o sigue el borde.
    pub fuera: [u32; 2],
    /// Por debajo de esta opacidad no se ve, y por encima se ve del todo.
    pub corte: Option<f32>,
    /// Se vacía al pasarla a la gráfica: sin comprimir ocupan muchísimo.
    pub rgba: std::sync::Mutex<Vec<u8>>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Propiedad {
    Mover,
    Girar,
    Escalar,
}

pub(crate) struct Canal {
    pub nodo: usize,
    pub propiedad: Propiedad,
    pub tiempos: Vec<f32>,
    pub valores: Vec<Vec4>,
    pub escalon: bool,
}

pub struct Animacion {
    pub(crate) canales: Vec<Canal>,
    pub duracion: f32,
}

pub struct Modelo {
    pub nodos: Vec<Nodo>,
    /// Los padres van siempre antes que sus hijos.
    pub(crate) orden: Vec<usize>,
    pub mallas: Vec<Malla>,
    pieles: Vec<(Vec<usize>, Vec<Mat4>)>,
    pub imagenes: Vec<Imagen>,
    pub animaciones: HashMap<String, Animacion>,
    pub escala: f32,
    /// Lo que pone de pie y de frente a los modelos de fuera.
    pub(crate) raiz: Mat4,
    tela: Option<Tela>,
}

/// Una animación en un instante, con cuánto pesa en la mezcla (0..1).
pub struct Capa<'a> {
    pub nombre: &'a str,
    pub tiempo: f32,
    pub peso: f32,
}

/// Cómo usa un material una imagen.
#[derive(PartialEq)]
struct Uso {
    imagen: usize,
    modo: gltf::material::AlphaMode,
    corte: f32,
    color: [f32; 4],
    fuera: [u32; 2],
}

impl Uso {
    fn aplicar(&self, (ancho, alto, rgba): &(u32, u32, Vec<u8>)) -> Imagen {
        use gltf::material::AlphaMode as A;
        let mut rgba = rgba.clone();
        if self.color != [1.0; 4] {
            // El color va en luz lineal, y la imagen no.
            let k: [f32; 4] = std::array::from_fn(|i| self.color[i].clamp(0.0, 1.0).powf(if i < 3 { 1.0 / 2.2 } else { 1.0 }));
            rgba.chunks_exact_mut(4).for_each(|p| p.iter_mut().zip(k).for_each(|(c, k)| *c = (*c as f32 * k + 0.5) as u8));
        }
        // Sin transparencia, lo que diga la imagen de ella no cuenta: el juego tampoco lo mira.
        if self.modo == A::Opaque {
            rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        }
        Imagen { ancho: *ancho, alto: *alto, fuera: self.fuera, corte: (self.modo == A::Mask).then_some(self.corte), rgba: rgba.into() }
    }
}

#[derive(serde::Deserialize)]
struct Extras {
    tela: Vec<Pieza>,
}

impl Modelo {
    pub fn cargar(ruta: &Path) -> Result<Self> {
        let (doc, buffers, imagenes) =
            gltf::import(ruta).with_context(|| format!("no se pudo leer {}", ruta.display()))?;
        let datos = |b: gltf::Buffer| buffers.get(b.index()).map(|d| d.0.as_slice());

        let mut nodos: Vec<Nodo> = doc
            .nodes()
            .map(|n| {
                let (t, r, s) = n.transform().decomposed();
                Nodo {
                    nombre: n.name().unwrap_or_default().to_owned(),
                    padre: None,
                    t: t.into(),
                    r: Quat::from_array(r).normalize(),
                    s: s.into(),
                }
            })
            .collect();
        for n in doc.nodes() {
            for h in n.children() {
                nodos[h.index()].padre = Some(n.index());
            }
        }
        let mut orden = Vec::with_capacity(nodos.len());
        let mut pila: Vec<_> = (0..nodos.len()).filter(|&i| nodos[i].padre.is_none()).collect();
        let hijos: Vec<Vec<usize>> = doc.nodes().map(|n| n.children().map(|h| h.index()).collect()).collect();
        while let Some(i) = pila.pop() {
            orden.push(i);
            pila.extend(&hijos[i]);
        }

        let mut mallas = Vec::new();
        // La misma imagen puede ir con transparencia en un material y sin ella, o con otro color, en otro.
        let mut usos: Vec<Uso> = Vec::new();
        for n in doc.nodes() {
            let Some(m) = n.mesh() else { continue };
            for p in m.primitives() {
                let l = p.reader(datos);
                let mut pos: Vec<Vec3> = l.read_positions().context("malla sin posiciones")?.map(Vec3::from).collect();
                let v = pos.len();
                if let (Some(pesos), nuestras) = (m.weights(), &mut pos) {
                    // Las formas que el modelo lleva ya puestas: la de los ojos, la de la cara…
                    for ((mueve, _, _), &peso) in l.read_morph_targets().zip(pesos).filter(|x| *x.1 != 0.0) {
                        for (p, d) in nuestras.iter_mut().zip(mueve.into_iter().flatten()) {
                            *p += Vec3::from(d) * peso;
                        }
                    }
                }
                let material = p.material();
                // Hay texturas con varios dibujos (los ojos, cuatro columnas) y se usa solo un trozo.
                let color = material.pbr_metallic_roughness().base_color_texture();
                let cambio = color.as_ref().and_then(|t| t.texture_transform());
                let cual_uv = cambio.as_ref().and_then(|t| t.tex_coord()).or(color.as_ref().map(|t| t.tex_coord())).unwrap_or(0);
                let (mover, medida, giro) = cambio
                    // El panel de luces no: ese lo dibuja la app, y así repetiría el texto 48 veces.
                    .filter(|_| n.name() != Some("musicname"))
                    .map_or(([0.0; 2], [1.0; 2], 0.0), |t| (t.offset(), t.scale(), t.rotation()));
                let (sen, cos) = giro.sin_cos();
                let trozo = |[x, y]: [f32; 2]| {
                    let (x, y) = (x * medida[0], y * medida[1]);
                    [x * cos + y * sen + mover[0], y * cos - x * sen + mover[1]]
                };
                mallas.push(Malla {
                    nodo: n.index(),
                    piel: n.skin().map(|s| s.index()),
                    nor: l.read_normals().map_or(vec![Vec3::Z; v], |x| x.map(Vec3::from).collect()),
                    contorno: contorno(&p, &datos).unwrap_or(vec![1.0; v]),
                    uv: l.read_tex_coords(cual_uv).map_or(vec![[0.0; 2]; v], |x| x.into_f32().map(trozo).collect()),
                    huesos: l.read_joints(0).map_or(vec![], |x| x.into_u16().collect()),
                    pesos: l.read_weights(0).map_or(vec![], |x| x.into_f32().collect()),
                    indices: l.read_indices().map_or((0..v as u32).collect(), |x| x.into_u32().collect()),
                    imagen: color.map(|t| {
                        let (t, s) = (t.texture(), t.texture().sampler());
                        let u = Uso {
                            imagen: t.source().index(),
                            modo: material.alpha_mode(),
                            corte: material.alpha_cutoff().unwrap_or(0.5),
                            color: material.pbr_metallic_roughness().base_color_factor(),
                            fuera: [s.wrap_s().as_gl_enum(), s.wrap_t().as_gl_enum()],
                        };
                        usos.iter().position(|x| *x == u).unwrap_or_else(|| {
                            usos.push(u);
                            usos.len() - 1
                        })
                    }),
                    mezcla: material.alpha_mode() == gltf::material::AlphaMode::Blend,
                    pos,
                });
            }
        }

        let pieles = doc
            .skins()
            .map(|s| {
                let huesos: Vec<usize> = s.joints().map(|j| j.index()).collect();
                let inversas = s
                    .reader(datos)
                    .read_inverse_bind_matrices()
                    .map_or(vec![Mat4::IDENTITY; huesos.len()], |x| x.map(|m| Mat4::from_cols_array_2d(&m)).collect());
                (huesos, inversas)
            })
            .collect();

        let mut animaciones = HashMap::new();
        for a in doc.animations() {
            let mut canales = Vec::new();
            for c in a.channels() {
                let l = c.reader(datos);
                let (Some(tiempos), Some(salidas)) = (l.read_inputs(), l.read_outputs()) else { continue };
                use gltf::animation::util::ReadOutputs as R;
                let (propiedad, valores): (_, Vec<Vec4>) = match salidas {
                    R::Translations(x) => (Propiedad::Mover, x.map(|v| Vec3::from(v).extend(0.0)).collect()),
                    R::Rotations(x) => (Propiedad::Girar, x.into_f32().map(Vec4::from).collect()),
                    R::Scales(x) => (Propiedad::Escalar, x.map(|v| Vec3::from(v).extend(0.0)).collect()),
                    R::MorphTargetWeights(_) => continue,
                };
                let tiempos: Vec<f32> = tiempos.collect();
                if tiempos.is_empty() || tiempos.len() != valores.len() {
                    continue;
                }
                canales.push(Canal {
                    nodo: c.target().node().index(),
                    propiedad,
                    tiempos,
                    valores,
                    escalon: c.sampler().interpolation() == gltf::animation::Interpolation::Step,
                });
            }
            let duracion = canales.iter().filter_map(|c| c.tiempos.last().copied()).fold(0.0, f32::max);
            animaciones.insert(a.name().unwrap_or_default().to_owned(), Animacion { canales, duracion });
        }

        let imagenes: Vec<(u32, u32, Vec<u8>)> = imagenes
            .into_iter()
            .map(|i| {
                use gltf::image::Format as F;
                let rgba = match i.format {
                    F::R8G8B8A8 => i.pixels,
                    F::R8G8B8 => i.pixels.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
                    F::R8 => i.pixels.iter().flat_map(|&p| [p, p, p, 255]).collect(),
                    F::R8G8 => i.pixels.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
                    F::R16G16B16A16 => i.pixels.chunks_exact(2).map(|p| p[1]).collect(),
                    F::R16G16B16 => i.pixels.chunks_exact(6).flat_map(|p| [p[1], p[3], p[5], 255]).collect(),
                    F::R16 => i.pixels.chunks_exact(2).flat_map(|p| [p[1], p[1], p[1], 255]).collect(),
                    f => anyhow::bail!("formato de imagen no previsto: {f:?}"),
                };
                Ok((i.width, i.height, rgba))
            })
            .collect::<Result<_>>()?;
        let imagenes = usos.iter().map(|u| u.aplicar(&imagenes[u.imagen])).collect();
        let mut m = Self { nodos, orden, mallas, pieles, imagenes, animaciones, escala: 1.0, raiz: Mat4::IDENTITY, tela: None };
        if let Some(piezas) = doc.as_json().extras.as_ref().and_then(|x| serde_json::from_str::<Extras>(x.get()).ok()) {
            // Los datos del juego van en las medidas del esqueleto, antes de darle su estatura.
            let quieto = m.postura(&[]);
            let k = 1.0 / m.nodos.iter().position(|n| n.nombre == "Hip").map_or(1.0, |c| quieto[c].x_axis.truncate().length());
            let quieto: Vec<Mat4> = quieto.into_iter().map(|g| Mat4::from_scale(Vec3::splat(k)) * g).collect();
            m.tela = Tela::nueva(piezas.tela, &m.nodos, &m.orden, &m.mallas, &quieto, &m.pieles);
        }
        Ok(m)
    }

    /// Los trajes van sin movimientos: toma los del mismo chibi con el uniforme, hueso por hueso.
    pub fn bailar_como(&mut self, otro: Modelo) {
        let mios: HashMap<&str, usize> = self.nodos.iter().enumerate().map(|(i, n)| (n.nombre.as_str(), i)).collect();
        let pareja: Vec<Option<usize>> = otro.nodos.iter().map(|n| mios.get(n.nombre.as_str()).copied()).collect();
        self.animaciones = otro.animaciones;
        for a in self.animaciones.values_mut() {
            a.canales.retain_mut(|c| pareja[c.nodo].map(|n| c.nodo = n).is_some());
        }
        self.que_no_falte_la_cara();
    }

    /// Hay una copia de cada ojo, boca y ceja por gesto, y cada baile enseña la suya. Si a este modelo le
    /// falta esa, se queda con la que lleva puesta: esconderlas todas lo dejaría sin ojos.
    pub(crate) fn que_no_falte_la_cara(&mut self) {
        let nodos = &self.nodos;
        let pieza = |n: usize| nodos[n].nombre.rsplit_once('_').map_or("", |x| x.0);
        for a in self.animaciones.values_mut() {
            let se_ven: std::collections::HashSet<String> = a.canales.iter()
                .filter(|c| c.propiedad == Propiedad::Escalar && c.valores.iter().any(|v| v.truncate() != Vec3::ZERO))
                .map(|c| pieza(c.nodo).to_owned())
                .collect();
            a.canales.retain(|c| c.propiedad != Propiedad::Escalar || !pieza(c.nodo).starts_with("M_") || se_ven.contains(pieza(c.nodo)));
        }
    }

    /// Los modelos normales bailan como los chibis: mismos huesos y mismos giros. Lo único que se mueve
    /// de sitio es la cadera, y en proporción a lo largas que son las piernas.
    pub fn bailar_como_chibi(&mut self, mut chibi: Modelo) {
        let sitio = |m: &Modelo, n: &str| m.nodos.iter().find(|x| x.nombre == n).map(|x| x.t);
        let k = match (sitio(self, "Hip"), sitio(&chibi, "Hip")) {
            (Some(a), Some(b)) if b.y > 0.01 => a.y / b.y,
            _ => 1.0,
        };
        for a in chibi.animaciones.values_mut() {
            a.canales.retain_mut(|c| match c.propiedad {
                Propiedad::Girar => true,
                Propiedad::Mover => {
                    let n = &chibi.nodos[c.nodo];
                    let Some(mio) = matches!(n.nombre.as_str(), "Hip" | "Position").then(|| sitio(self, &n.nombre)).flatten() else { return false };
                    for v in &mut c.valores {
                        *v = (mio + (v.truncate() - n.t) * k).extend(0.0);
                    }
                    true
                }
                Propiedad::Escalar => false,
            });
        }
        self.bailar_como(chibi);
    }

    /// Matriz global de cada nodo con las animaciones aplicadas.
    pub fn postura(&self, capas: &[Capa]) -> Vec<Mat4> {
        self.colocar(capas).1
    }

    /// Lo mismo, y con la falda, el pelo y la cola movidos lo que les toca en `dt` segundos.
    pub fn postura_con_tela(&self, capas: &[Capa], vaiven: &mut Vaiven, dt: f32) -> Vec<Mat4> {
        let (local, mut global) = self.colocar(capas);
        if let Some(t) = &self.tela {
            t.mover(vaiven, &self.nodos, &local, &mut global, dt);
        }
        global
    }

    #[cfg(test)]
    pub fn tela(&self) -> Option<&Tela> {
        self.tela.as_ref()
    }

    fn colocar(&self, capas: &[Capa]) -> (Vec<(Vec3, Quat, Vec3)>, Vec<Mat4>) {
        let mut local: Vec<(Vec3, Quat, Vec3)> = self.nodos.iter().map(|n| (n.t, n.r, n.s)).collect();
        for capa in capas {
            let Some(a) = self.animaciones.get(capa.nombre) else { continue };
            for c in &a.canales {
                let v = c.valor(capa.tiempo);
                let l = &mut local[c.nodo];
                match c.propiedad {
                    Propiedad::Mover => l.0 = l.0.lerp(v.truncate(), capa.peso),
                    Propiedad::Girar => l.1 = l.1.slerp(Quat::from_vec4(v).normalize(), capa.peso),
                    // La cara se cambia de golpe: a medias se verían dos bocas a la vez.
                    Propiedad::Escalar if capa.peso >= 0.5 => l.2 = v.truncate(),
                    Propiedad::Escalar => {}
                }
            }
        }
        let mut global = vec![Mat4::IDENTITY; self.nodos.len()];
        for &i in &self.orden {
            let (t, r, s) = local[i];
            let m = Mat4::from_scale_rotation_translation(s, r, t);
            global[i] = self.nodos[i].padre.map_or(Mat4::from_scale(Vec3::splat(self.escala)) * self.raiz * m, |p| global[p] * m);
        }
        (local, global)
    }

    /// Vértices ya colocados (posición, normal y uv: 8 números cada uno).
    pub fn vertices(&self, malla: &Malla, global: &[Mat4], salida: &mut Vec<f32>) {
        salida.clear();
        salida.reserve(malla.pos.len() * 8);
        let huesos: Vec<Mat4> = malla.piel.map_or(vec![], |p| {
            let (h, inv) = &self.pieles[p];
            h.iter().zip(inv).map(|(&h, i)| global[h] * *i).collect()
        });
        for v in 0..malla.pos.len() {
            let m = if huesos.is_empty() || malla.huesos.is_empty() {
                global[malla.nodo]
            } else {
                (0..4).fold(Mat4::ZERO, |m, k| {
                    let peso = malla.pesos[v][k];
                    if peso > 0.0 { m + huesos[malla.huesos[v][k] as usize] * peso } else { m }
                })
            };
            let p = m.transform_point3(malla.pos[v]);
            let n = m.transform_vector3(malla.nor[v]).normalize_or_zero() * malla.contorno[v];
            salida.extend([p.x, p.y, p.z, n.x, n.y, n.z, malla.uv[v][0], malla.uv[v][1]]);
        }
    }
}

/// El juego lo guarda en el rojo del color de los vértices.
fn contorno<'a>(p: &gltf::Primitive, datos: &impl Fn(gltf::Buffer) -> Option<&'a [u8]>) -> Option<Vec<f32>> {
    let a = p.get(&gltf::Semantic::Extras("COLOR_UNITY".into()))?;
    let v = a.view()?;
    let b = datos(v.buffer())?.get(v.offset() + a.offset()..)?;
    let paso = v.stride().unwrap_or(a.size());
    (0..a.count()).map(|i| b.get(i * paso).map(|&r| r as f32 / 255.0)).collect()
}

impl Canal {
    fn valor(&self, t: f32) -> Vec4 {
        let i = self.tiempos.partition_point(|&x| x <= t);
        if i == 0 {
            return self.valores[0];
        }
        if i == self.tiempos.len() || self.escalon {
            return self.valores[i - 1];
        }
        let (a, b) = (self.tiempos[i - 1], self.tiempos[i]);
        let k = (t - a) / (b - a).max(1e-6);
        let (x, y) = (self.valores[i - 1], self.valores[i]);
        match self.propiedad {
            Propiedad::Girar => Quat::from_vec4(x).normalize().slerp(Quat::from_vec4(y).normalize(), k).into(),
            _ => x.lerp(y, k),
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    #[ignore = "necesita los modelos sacados del juego"]
    fn el_letrero_no_se_repite() {
        for j in ["global", "jp"] {
            let m = Modelo::cargar(&Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("modelos/{j}/jukebox/caja.glb"))).unwrap();
            let panel = m.mallas.iter().find(|x| m.nodos[x.nodo].nombre == "musicname").unwrap();
            assert!(panel.uv.iter().flatten().all(|v| (0.0..=1.0).contains(v)), "{j}");
        }
    }
}
