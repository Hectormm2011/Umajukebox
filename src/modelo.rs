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
        for n in doc.nodes() {
            let Some(m) = n.mesh() else { continue };
            for p in m.primitives() {
                let l = p.reader(datos);
                let pos: Vec<Vec3> = l.read_positions().context("malla sin posiciones")?.map(Vec3::from).collect();
                let v = pos.len();
                let material = p.material();
                // Hay texturas con varios dibujos (los ojos, cuatro columnas) y se usa solo un trozo.
                let (mover, medida) = material
                    .pbr_metallic_roughness()
                    .base_color_texture()
                    .and_then(|t| t.texture_transform())
                    // El panel de luces no: ese lo dibuja la app, y así repetiría el texto 48 veces.
                    .filter(|_| n.name() != Some("musicname"))
                    .map_or(([0.0; 2], [1.0; 2]), |t| (t.offset(), t.scale()));
                let trozo = |[x, y]: [f32; 2]| [x * medida[0] + mover[0], y * medida[1] + mover[1]];
                mallas.push(Malla {
                    nodo: n.index(),
                    piel: n.skin().map(|s| s.index()),
                    nor: l.read_normals().map_or(vec![Vec3::Z; v], |x| x.map(Vec3::from).collect()),
                    contorno: contorno(&p, &datos).unwrap_or(vec![1.0; v]),
                    uv: l.read_tex_coords(0).map_or(vec![[0.0; 2]; v], |x| x.into_f32().map(trozo).collect()),
                    huesos: l.read_joints(0).map_or(vec![], |x| x.into_u16().collect()),
                    pesos: l.read_weights(0).map_or(vec![], |x| x.into_f32().collect()),
                    indices: l.read_indices().map_or((0..v as u32).collect(), |x| x.into_u32().collect()),
                    imagen: material
                        .pbr_metallic_roughness()
                        .base_color_texture()
                        .map(|t| t.texture().source().index()),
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

        let imagenes = imagenes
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
                Ok(Imagen { ancho: i.width, alto: i.height, rgba: rgba.into() })
            })
            .collect::<Result<_>>()?;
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
