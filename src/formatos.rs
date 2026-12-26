mod blend;
mod dae;
mod fbx;
mod gltf_suelto;
mod mmd;
mod obj;

use anyhow::{Context, Result, ensure};
use glam::{Mat3, Mat4, Vec3};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

const NO: &str = "Ese archivo está dañado";
const VACIO: &str = "Ese archivo no tiene ningún modelo";
const GRANDE: &str = "Ese archivo es demasiado grande";
const TOPE: u64 = 2 << 30;
const LADO: u32 = 1024;
const FOTOS: [&str; 11] = ["png", "jpg", "jpeg", "tga", "bmp", "webp", "dds", "tif", "tiff", "gif", "jfif"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Formato {
    Gltf,
    Fbx,
    Blend,
    Pmx,
    Pmd,
    Dae,
    Obj,
}

pub fn cual(nombre: &str, c: &[u8]) -> Option<Formato> {
    let ext = nombre.rsplit_once('.')?.1.to_lowercase();
    let es = |m: &[u8]| c.starts_with(m);
    Some(match ext.as_str() {
        "gltf" => Formato::Gltf,
        "fbx" => Formato::Fbx,
        "blend" if es(b"BLENDER") || es(b"\x28\xB5\x2F\xFD") || es(b"\x1F\x8B") => Formato::Blend,
        "pmx" if es(b"PMX ") || es(b"Pmx ") => Formato::Pmx,
        "pmd" if es(b"Pmd") => Formato::Pmd,
        "dae" => Formato::Dae,
        "obj" if !c.contains(&0) => Formato::Obj,
        _ => return None,
    })
}

pub fn a_glb(de: &Path, que: Formato, cerca: &Cerca) -> Result<Vec<u8>> {
    ensure!(de.metadata()?.len() < TOPE, GRANDE);
    let b = std::fs::read(de).context(NO)?;
    if que == Formato::Gltf {
        return gltf_suelto::juntar(&b, cerca);
    }
    let mut e = Escena::nueva(cerca);
    match que {
        Formato::Blend => blend::leer(b, &mut e),
        Formato::Fbx => fbx::leer(&b, &mut e),
        Formato::Pmx => mmd::leer_pmx(&b, &mut e),
        Formato::Pmd => mmd::leer_pmd(&b, &mut e),
        Formato::Dae => dae::leer(&b, &mut e),
        _ => obj::leer(&b, &mut e),
    }?;
    e.terminar()
}

#[derive(Default)]
pub struct Cerca {
    l: Vec<(String, PathBuf)>,
}

impl Cerca {
    pub fn nueva(l: impl IntoIterator<Item = (String, PathBuf)>) -> Self {
        Self { l: l.into_iter().map(|(r, p)| (r.replace('\\', "/").to_lowercase(), p)).collect() }
    }

    pub fn mirar_al_lado(&mut self, modelo: &Path) {
        let Some(d) = modelo.parent() else { return };
        let mut pilas = vec![(d.to_owned(), 0)];
        if let Some(arriba) = d.parent() {
            let vale = |p: &Path| {
                let n = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
                p.is_dir() && ["tex", "image", "img", "map", "material"].iter().any(|x| n.starts_with(x))
            };
            pilas.extend(std::fs::read_dir(arriba).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| vale(p)).take(10).map(|p| (p, 1)));
        }
        let mut vistos = 0;
        while let Some((d, hondo)) = pilas.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                vistos += 1;
                if vistos > 5000 {
                    return;
                }
                let p = e.path();
                match e.file_type() {
                    Ok(t) if t.is_dir() && hondo < 2 => pilas.push((p, hondo + 1)),
                    Ok(t) if t.is_file() => self.l.push((p.to_string_lossy().replace('\\', "/").to_lowercase(), p)),
                    _ => {}
                }
            }
        }
    }

    fn buscar(&self, ruta: &str) -> Option<&Path> {
        let limpia = sin_por_ciento(ruta).replace('\\', "/").to_lowercase();
        let partes: Vec<&str> = limpia.split('/').filter(|p| !["", ".", "..", "file:"].contains(p)).collect();
        let nombre = *partes.last()?;
        let iguales = |r: &str| r.rsplit('/').zip(partes.iter().rev()).take_while(|(a, b)| a == *b).count();
        if let Some(x) = self.l.iter().max_by_key(|x| iguales(&x.0)).filter(|x| iguales(&x.0) > 0) {
            return Some(&x.1);
        }
        let tronco = nombre.rsplit_once('.').map_or(nombre, |x| x.0);
        self.fotos().find(|x| x.0 == tronco).map(|x| x.1)
    }

    fn fotos(&self) -> impl Iterator<Item = (&str, &Path)> {
        self.l.iter().filter_map(|(r, p)| {
            let (tronco, ext) = r.rsplit('/').next()?.rsplit_once('.')?;
            FOTOS.contains(&ext).then_some((tronco, p.as_path()))
        })
    }

    fn de_material(&self, material: &str) -> Option<&Path> {
        let m = material.to_lowercase();
        let color = |t: &str| {
            let r = t.replacen(&m, "", 1).replace([' ', '_', '-', '.'], "");
            r.is_empty() || ["basecolor", "diffuse", "albedo", "color", "diff", "col"].iter().any(|x| r.ends_with(x)) || r == "d"
        };
        if m.chars().count() < 4 {
            return None;
        }
        self.fotos().filter(|x| x.0.starts_with(&m) && color(x.0)).min_by_key(|x| x.0.len()).map(|x| x.1)
    }
}

fn sin_por_ciento(s: &str) -> String {
    let b = s.as_bytes();
    let (mut r, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let cifra = |k: usize| b.get(i + k).and_then(|c| (*c as char).to_digit(16));
        match (b[i], cifra(1), cifra(2)) {
            (b'%', Some(a), Some(c)) => {
                r.push((a * 16 + c) as u8);
                i += 3;
            }
            (c, ..) => {
                r.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(r).unwrap_or_else(|_| s.to_owned())
}

pub(self) struct Hueso {
    nombre: String,
    padre: Option<usize>,
    sitio: Mat4,
}

struct Material {
    nombre: String,
    color: [f32; 4],
    foto: Option<usize>,
    alfa: Alfa,
}

#[derive(Clone, Copy, PartialEq)]
enum Alfa {
    No,
    SiSeVe,
    Si,
}

struct Foto {
    png: Vec<u8>,
    huecos: f32,
    medias: f32,
}

#[derive(Default)]
struct Trozo {
    material: usize,
    pos: Vec<Vec3>,
    nor: Vec<Vec3>,
    uv: Vec<[f32; 2]>,
    huesos: Vec<[u16; 4]>,
    pesos: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

type Pesos = Vec<(usize, f32)>;

#[derive(Default, Clone)]
struct Caras {
    pos: Vec<Vec3>,
    pesos: Vec<Pesos>,
    esquinas: Vec<u32>,
    tramos: Vec<usize>,
    nor: Vec<Vec3>,
    uv: Vec<[f32; 2]>,
    material: Vec<usize>,
    planas: Vec<bool>,
}

impl Caras {
    fn cuantas(&self) -> usize {
        self.tramos.len().saturating_sub(1)
    }

    fn triangulos(indices: Vec<u32>) -> Self {
        let n = indices.len() / 3;
        Self { esquinas: indices, tramos: (0..=n).map(|i| i * 3).collect(), ..Default::default() }
    }

    fn cerrar(&mut self) {
        if self.tramos.is_empty() {
            self.tramos.push(0);
        }
        self.tramos.push(self.esquinas.len());
    }
}

struct Escena<'a> {
    cerca: &'a Cerca,
    huesos: Vec<Hueso>,
    materiales: Vec<Material>,
    fotos: Vec<Foto>,
    puestas: HashMap<String, Option<usize>>,
    trozos: Vec<Trozo>,
}

fn normal_de(p: &[Vec3]) -> Vec3 {
    (0..p.len()).map(|i| (p[i] - p[0]).cross(p[(i + 1) % p.len()] - p[0])).sum()
}

fn triangular(p: &[Vec3], n: Vec3) -> Vec<[usize; 3]> {
    if p.len() == 3 {
        return vec![[0, 1, 2]];
    }
    let bien = |a: usize, b: usize, c: usize| (p[b] - p[a]).cross(p[c] - p[a]).dot(n) >= 0.0;
    if p.len() == 4 {
        let (una, otra) = (bien(0, 1, 2) && bien(0, 2, 3), bien(0, 1, 3) && bien(1, 2, 3));
        let corta = p[0].distance_squared(p[2]) <= p[1].distance_squared(p[3]);
        return if una && (corta || !otra) { vec![[0, 1, 2], [0, 2, 3]] } else { vec![[0, 1, 3], [1, 2, 3]] };
    }
    let (mut quedan, mut r): (Vec<usize>, _) = ((0..p.len()).collect(), vec![]);
    while quedan.len() > 3 {
        let k = quedan.len();
        let oreja = (0..k).find(|&i| {
            let (a, b, c) = (quedan[(i + k - 1) % k], quedan[i], quedan[(i + 1) % k]);
            let dentro = |q: usize| {
                let lado = |x: usize, y: usize| (p[y] - p[x]).cross(p[q] - p[x]).dot(n) > 0.0;
                q != a && q != b && q != c && lado(a, b) && lado(b, c) && lado(c, a)
            };
            bien(a, b, c) && (k > 64 || !quedan.iter().any(|&q| dentro(q)))
        });
        let i = oreja.unwrap_or(1);
        r.push([quedan[(i + k - 1) % k], quedan[i], quedan[(i + 1) % k]]);
        quedan.remove(i);
    }
    r.push([quedan[0], quedan[1], quedan[2]]);
    r
}

impl<'a> Escena<'a> {
    fn nueva(cerca: &'a Cerca) -> Self {
        Self { cerca, huesos: vec![], materiales: vec![], fotos: vec![], puestas: HashMap::new(), trozos: vec![] }
    }

    fn hueso(&mut self, nombre: impl Into<String>, padre: Option<usize>, sitio: Mat4) -> usize {
        self.huesos.push(Hueso { nombre: nombre.into(), padre, sitio });
        self.huesos.len() - 1
    }

    fn material(&mut self, nombre: impl Into<String>, color: [f32; 4], foto: Option<usize>, alfa: Alfa) -> usize {
        self.materiales.push(Material { nombre: nombre.into(), color, foto, alfa });
        self.materiales.len() - 1
    }

    fn foto(&mut self, clave: &str, b: &[u8]) -> Option<usize> {
        if let Some(f) = self.puestas.get(clave) {
            return *f;
        }
        let ext = clave.rsplit_once('.').map(|x| x.1.to_lowercase());
        let como = ext.and_then(image::ImageFormat::from_extension);
        let abierta = image::load_from_memory(b).ok().or_else(|| image::load_from_memory_with_format(b, como?).ok());
        let f = abierta.and_then(|i| {
            let k = LADO as f32 / i.width().max(i.height()) as f32;
            let i = i.into_rgba8();
            let i = if k < 1.0 {
                image::imageops::thumbnail(&i, ((i.width() as f32 * k) as u32).max(1), ((i.height() as f32 * k) as u32).max(1))
            } else {
                i
            };
            let parte = |f: fn(u8) -> bool| i.pixels().filter(|p| f(p.0[3])).count() as f32 / (i.width() * i.height()).max(1) as f32;
            let (huecos, medias) = (parte(|a| a < 10), parte(|a| (10..246).contains(&a)));
            let mut png = std::io::Cursor::new(vec![]);
            i.write_to(&mut png, image::ImageFormat::Png).ok()?;
            self.fotos.push(Foto { png: png.into_inner(), huecos, medias });
            Some(self.fotos.len() - 1)
        });
        self.puestas.insert(clave.to_owned(), f);
        f
    }

    fn foto_de(&mut self, ruta: &str) -> Option<usize> {
        if ruta.trim().is_empty() {
            return None;
        }
        let p = self.cerca.buscar(ruta)?.to_owned();
        self.foto_en(&p)
    }

    fn foto_en(&mut self, p: &Path) -> Option<usize> {
        let clave = p.to_string_lossy().into_owned();
        if let Some(f) = self.puestas.get(&clave) {
            return *f;
        }
        self.foto(&clave, &std::fs::read(p).ok()?)
    }

    fn foto_del_material(&mut self, nombre: &str) -> Option<usize> {
        let p = self.cerca.de_material(nombre)?.to_owned();
        self.foto_en(&p)
    }

    fn anadir(&mut self, c: Caras, materiales: &[Option<usize>], al_reves: bool) {
        let nv = c.pos.len();
        let cara = |f: usize| c.tramos[f]..c.tramos[f + 1];
        let vale = |f: usize| {
            let r = cara(f);
            r.len() >= 3 && r.end <= c.esquinas.len() && c.esquinas[r].iter().all(|&v| (v as usize) < nv && c.pos[v as usize].is_finite())
        };
        let signo = if al_reves { -1.0 } else { 1.0 };
        let normales: Vec<Vec3> = (0..c.cuantas())
            .map(|f| if vale(f) { normal_de(&cara(f).map(|e| c.pos[c.esquinas[e] as usize]).collect::<Vec<_>>()) } else { Vec3::ZERO })
            .collect();
        let propias = c.nor.len() == c.esquinas.len();
        let plana = |f: usize| c.planas.get(f).copied().unwrap_or(false);
        let mut suaves = vec![Vec3::ZERO; if propias { 0 } else { nv }];
        if !propias {
            for f in (0..c.cuantas()).filter(|&f| vale(f) && !plana(f)) {
                for e in cara(f) {
                    suaves[c.esquinas[e] as usize] += normales[f];
                }
            }
        }
        let con_piel = c.pesos.iter().any(|p| !p.is_empty());
        let mut hechos: HashMap<usize, (Trozo, HashMap<(u32, [u32; 5]), u32>)> = HashMap::new();
        for f in 0..c.cuantas() {
            let m = c.material.get(f).copied().unwrap_or(0);
            let m = materiales.get(m).or(materiales.last()).copied().unwrap_or_default();
            let (true, Some(m)) = (vale(f), m) else { continue };
            let (t, ya) = hechos.entry(m).or_insert_with(|| (Trozo { material: m, ..Default::default() }, HashMap::new()));
            let mut suyos = vec![];
            for e in cara(f) {
                let v = c.esquinas[e] as usize;
                let n = if propias { c.nor[e] } else if plana(f) { normales[f] * signo } else { suaves[v] * signo };
                let n = n.try_normalize().or((normales[f] * signo).try_normalize()).unwrap_or(Vec3::Y);
                let uv = c.uv.get(e).copied().filter(|u| u[0].is_finite() && u[1].is_finite()).unwrap_or_default();
                let clave = (v as u32, [n.x, n.y, n.z, uv[0], uv[1]].map(|x| ((x * 8192.0).round() / 8192.0 + 0.0).to_bits()));
                suyos.push(*ya.entry(clave).or_insert_with(|| {
                    t.pos.push(c.pos[v]);
                    t.nor.push(n);
                    t.uv.push(uv);
                    if con_piel {
                        let mut p: Pesos = vec![];
                        for &(h, w) in c.pesos.get(v).into_iter().flatten().filter(|x| x.1 > 0.0 && x.1.is_finite()) {
                            match p.iter_mut().find(|x| x.0 == h) {
                                Some(x) => x.1 += w,
                                None => p.push((h, w)),
                            }
                        }
                        p.sort_by(|a, b| b.1.total_cmp(&a.1));
                        p.truncate(4);
                        if p.is_empty() {
                            p.push((0, 1.0));
                        }
                        let suma: f32 = p.iter().map(|x| x.1).sum();
                        let de = |i: usize| p.get(i).copied().unwrap_or_default();
                        t.huesos.push(std::array::from_fn(|i| de(i).0 as u16));
                        t.pesos.push(std::array::from_fn(|i| de(i).1 / suma));
                    }
                    t.pos.len() as u32 - 1
                }));
            }
            let puntos: Vec<Vec3> = cara(f).map(|e| c.pos[c.esquinas[e] as usize]).collect();
            for [x, y, z] in triangular(&puntos, normales[f]) {
                t.indices.extend(if al_reves { [suyos[x], suyos[z], suyos[y]] } else { [suyos[x], suyos[y], suyos[z]] });
            }
        }
        let mut l: Vec<_> = hechos.into_values().map(|x| x.0).filter(|t| !t.indices.is_empty()).collect();
        l.sort_by_key(|t| t.material);
        self.trozos.extend(l);
    }

    fn pegar_lo_suelto(&mut self) {
        let caja = |l: &mut dyn Iterator<Item = &Trozo>| l.flat_map(|t| &t.pos).fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        let (a, b) = caja(&mut self.trozos.iter().filter(|t| !t.huesos.is_empty()));
        if self.huesos.is_empty() || a.x > b.x {
            return;
        }
        let aire = (b - a).max_element() * 0.15;
        let mut usados = vec![false; self.huesos.len()];
        for t in &self.trozos {
            t.huesos.iter().zip(&t.pesos).for_each(|(h, p)| (0..4).filter(|&k| p[k] > 0.0).for_each(|k| usados[h[k] as usize] = true));
        }
        let (huesos, mut l) = (&self.huesos, std::mem::take(&mut self.trozos));
        l.retain_mut(|t| {
            if !t.huesos.is_empty() {
                return true;
            }
            let (c, d) = caja(&mut std::iter::once(&*t));
            if c.cmplt(a - aire).any() || d.cmpgt(b + aire).any() {
                return false;
            }
            let medio = (c + d) / 2.0;
            let lejos = |i: usize| huesos[i].sitio.w_axis.truncate().distance_squared(medio);
            let h = (0..huesos.len()).filter(|&i| usados[i]).min_by(|&i, &j| lejos(i).total_cmp(&lejos(j))).unwrap_or(0);
            t.huesos = vec![[h as u16, 0, 0, 0]; t.pos.len()];
            t.pesos = vec![[1.0, 0.0, 0.0, 0.0]; t.pos.len()];
            true
        });
        self.trozos = l;
    }

    fn quitar_huesos_sin_uso(&mut self) {
        let mut sirve = vec![false; self.huesos.len()];
        for t in &self.trozos {
            for (h, p) in t.huesos.iter().zip(&t.pesos) {
                for k in (0..4).filter(|&k| p[k] > 0.0) {
                    let mut i = Some(h[k] as usize);
                    while let Some(x) = i.filter(|&x| !sirve[x]) {
                        sirve[x] = true;
                        i = self.huesos[x].padre;
                    }
                }
            }
        }
        let mut n = 0;
        let nuevo: Vec<usize> = sirve.iter().map(|&s| if s { n += 1; n - 1 } else { 0 }).collect();
        let mut i = 0;
        self.huesos.retain(|_| (sirve[i], i += 1).0);
        self.huesos.iter_mut().for_each(|h| h.padre = h.padre.map(|p| nuevo[p]));
        self.trozos.iter_mut().for_each(|t| t.huesos.iter_mut().flatten().for_each(|h| *h = nuevo[*h as usize] as u16));
    }

    fn a_metros(&mut self) {
        let alturas = self.trozos.iter().flat_map(|t| &t.pos).map(|p| p.y);
        let (a, b) = alturas.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
        let alto = b - a;
        if !alto.is_finite() || alto < 1e-6 || (0.4..5.0).contains(&alto) {
            return;
        }
        let k = 10f32.powi(-(alto / 0.5).log10().floor() as i32);
        self.trozos.iter_mut().flat_map(|t| &mut t.pos).for_each(|p| *p *= k);
        self.huesos.iter_mut().for_each(|h| h.sitio = Mat4::from_scale(Vec3::splat(k)) * h.sitio);
    }

    fn terminar(mut self) -> Result<Vec<u8>> {
        ensure!(!self.trozos.is_empty(), VACIO);
        ensure!(self.huesos.len() < u16::MAX as usize, GRANDE);
        self.pegar_lo_suelto();
        self.quitar_huesos_sin_uso();
        self.a_metros();
        let mut g = Glb::default();
        let sitios: Vec<Mat4> = self.huesos.iter().map(|h| recta(h.sitio)).collect();
        let mut nodos: Vec<Value> = vec![];
        for (i, h) in self.huesos.iter().enumerate() {
            let local = h.padre.map_or(sitios[i], |p| sitios[p].inverse() * sitios[i]);
            let (_, r, t) = local.to_scale_rotation_translation();
            let hijos: Vec<usize> = (0..self.huesos.len()).filter(|&j| self.huesos[j].padre == Some(i)).collect();
            let mut n = json!({"name": h.nombre, "translation": t.to_array(), "rotation": r.normalize().to_array()});
            if !hijos.is_empty() {
                n["children"] = json!(hijos);
            }
            nodos.push(n);
        }
        let mut raices: Vec<usize> = (0..self.huesos.len()).filter(|&i| self.huesos[i].padre.is_none()).collect();
        let mut mallas = vec![];
        for t in &self.trozos {
            let (a, b) = t.pos.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
            let pos = g.datos(t.pos.iter().flat_map(|p| p.to_array()).flat_map(f32::to_le_bytes), "VEC3", 5126, t.pos.len());
            (g.accesos[pos]["min"], g.accesos[pos]["max"]) = (json!(a.to_array()), json!(b.to_array()));
            let nor = g.datos(t.nor.iter().flat_map(|p| p.to_array()).flat_map(f32::to_le_bytes), "VEC3", 5126, t.nor.len());
            let uv = g.datos(t.uv.iter().flatten().flat_map(|x| x.to_le_bytes()), "VEC2", 5126, t.uv.len());
            let mut atributos = json!({"POSITION": pos, "NORMAL": nor, "TEXCOORD_0": uv});
            let mut nodo = json!({"mesh": mallas.len()});
            if !t.huesos.is_empty() {
                atributos["JOINTS_0"] = json!(g.datos(t.huesos.iter().flatten().flat_map(|x| x.to_le_bytes()), "VEC4", 5123, t.huesos.len()));
                atributos["WEIGHTS_0"] = json!(g.datos(t.pesos.iter().flatten().flat_map(|x| x.to_le_bytes()), "VEC4", 5126, t.pesos.len()));
                nodo["skin"] = json!(0);
            }
            let indices = g.datos(t.indices.iter().flat_map(|x| x.to_le_bytes()), "SCALAR", 5125, t.indices.len());
            mallas.push(json!({"primitives": [{"attributes": atributos, "indices": indices, "material": t.material}]}));
            raices.push(nodos.len());
            nodos.push(nodo);
        }
        let materiales: Vec<Value> = self.materiales.iter().map(|m| {
            let mut pbr = json!({"baseColorFactor": m.color, "metallicFactor": 0.0});
            let f = m.foto.map(|f| &self.fotos[f]);
            if let Some(f) = m.foto {
                pbr["baseColorTexture"] = json!({"index": f});
            }
            let modo = match (m.alfa, f) {
                (Alfa::No, _) => "OPAQUE",
                _ if m.color[3] < 0.99 => "BLEND",
                (Alfa::Si, Some(f)) if f.medias > 0.3 * f.huecos && f.medias > 0.002 => "BLEND",
                (Alfa::Si, Some(f)) if f.huecos + f.medias > 0.0 => "MASK",
                (Alfa::SiSeVe, Some(f)) if f.huecos > 0.01 && f.medias < 0.1 => "MASK",
                _ => "OPAQUE",
            };
            json!({"name": m.nombre, "pbrMetallicRoughness": pbr, "alphaMode": modo, "doubleSided": true})
        }).collect();
        let imagenes: Vec<Value> = self.fotos.iter().map(|f| json!({"mimeType": "image/png", "bufferView": g.vista(f.png.iter().copied())})).collect();
        let mut j = json!({
            "asset": {"version": "2.0", "generator": "Umajukebox"}, "scene": 0, "scenes": [{"nodes": raices}],
            "nodes": nodos, "meshes": mallas, "materials": materiales,
        });
        if !imagenes.is_empty() {
            j["textures"] = (0..imagenes.len()).map(|i| json!({"source": i, "sampler": 0})).collect();
            j["samplers"] = json!([{"wrapS": 10497, "wrapT": 10497}]);
            j["images"] = json!(imagenes);
        }
        if !self.huesos.is_empty() {
            let inversas = g.datos(sitios.iter().flat_map(|s| s.inverse().to_cols_array()).flat_map(f32::to_le_bytes), "MAT4", 5126, sitios.len());
            j["skins"] = json!([{"joints": (0..self.huesos.len()).collect::<Vec<_>>(), "inverseBindMatrices": inversas}]);
        }
        g.cerrar(j)
    }
}

fn recta(m: Mat4) -> Mat4 {
    let (x, y) = (m.x_axis.truncate(), m.y_axis.truncate());
    let y = y.try_normalize().unwrap_or(Vec3::Y);
    let x = (x - y * x.dot(y)).try_normalize().unwrap_or_else(|| y.any_orthonormal_vector());
    Mat4::from_translation(m.w_axis.truncate()) * Mat4::from_mat3(Mat3::from_cols(x, y, x.cross(y)))
}

fn lineal(c: f32) -> f32 {
    c.clamp(0.0, 1.0).powf(2.2)
}

#[derive(Default)]
struct Glb {
    bin: Vec<u8>,
    vistas: Vec<Value>,
    accesos: Vec<Value>,
}

impl Glb {
    fn vista(&mut self, b: impl IntoIterator<Item = u8>) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let en = self.bin.len();
        self.bin.extend(b);
        self.vistas.push(json!({"buffer": 0, "byteOffset": en, "byteLength": self.bin.len() - en}));
        self.vistas.len() - 1
    }

    fn datos(&mut self, b: impl IntoIterator<Item = u8>, tipo: &str, de: u32, n: usize) -> usize {
        let v = self.vista(b);
        self.accesos.push(json!({"bufferView": v, "componentType": de, "count": n, "type": tipo}));
        self.accesos.len() - 1
    }

    fn cerrar(mut self, mut j: Value) -> Result<Vec<u8>> {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        j["buffers"] = json!([{"byteLength": self.bin.len()}]);
        j["bufferViews"] = json!(self.vistas);
        j["accessors"] = json!(self.accesos);
        empaquetar(&j, &self.bin)
    }
}

fn empaquetar(j: &Value, bin: &[u8]) -> Result<Vec<u8>> {
    let mut texto = serde_json::to_vec(j)?;
    texto.resize(texto.len().next_multiple_of(4), b' ');
    let total = 28 + texto.len() + bin.len();
    ensure!(total < TOPE as usize && bin.len().is_multiple_of(4), GRANDE);
    let mut r = Vec::with_capacity(total);
    r.extend(b"glTF\x02\0\0\0");
    r.extend((total as u32).to_le_bytes());
    r.extend((texto.len() as u32).to_le_bytes());
    r.extend(b"JSON");
    r.extend(&texto);
    r.extend((bin.len() as u32).to_le_bytes());
    r.extend(b"BIN\0");
    r.extend(bin);
    Ok(r)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn leido(glb: &[u8]) -> (Value, Vec<Vec3>) {
        let n = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let j: Value = serde_json::from_slice(&glb[20..20 + n]).unwrap();
        let datos = &glb[28 + n..];
        let pos = j["meshes"].as_array().unwrap().iter().flat_map(|m| {
            let a = &j["accessors"][m["primitives"][0]["attributes"]["POSITION"].as_u64().unwrap() as usize];
            let v = &j["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
            let en = v["byteOffset"].as_u64().unwrap_or(0) as usize;
            datos[en..en + 12 * a["count"].as_u64().unwrap() as usize].chunks_exact(12).map(|p| Vec3::from_array(std::array::from_fn(|i| f32::from_le_bytes(p[4 * i..4 * i + 4].try_into().unwrap())))).collect::<Vec<_>>()
        }).collect();
        (j, pos)
    }

    fn mide(l: &[Vec3]) -> (Vec3, Vec3) {
        l.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)))
    }

    #[test]
    fn lee_blend() {
        let f = std::env::temp_dir().join(format!("cubo{}.blend", std::process::id()));
        std::fs::write(&f, include_bytes!("formatos/cubo.blend")).unwrap();
        let (j, pos) = leido(&a_glb(&f, Formato::Blend, &Cerca::default()).unwrap());
        std::fs::remove_file(&f).unwrap();
        let (a, b) = mide(&pos);
        assert!(a.abs_diff_eq(Vec3::new(-0.3, 1.0, -0.2), 1e-4) && b.abs_diff_eq(Vec3::new(0.3, 2.0, 0.2), 1e-4), "{a} {b}");
        let nombres: Vec<&str> = j["nodes"].as_array().unwrap().iter().filter_map(|n| n["name"].as_str()).collect();
        assert_eq!(nombres, ["Bajo", "Alto"]);
        assert_eq!(j["nodes"][0]["children"][0], 1);
        assert_eq!(j["skins"][0]["joints"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn lee_obj_en_centimetros() {
        let d = std::env::temp_dir().join(format!("obj{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.obj"), "mtllib a.mtl\nv 0 0 0\nv 100 0 0\nv 100 170 0\nv 0 170 0\nusemtl rojo\nf 1 2 3 4\nf -4 -2 -1\n").unwrap();
        std::fs::write(d.join("a.mtl"), "newmtl rojo\nKd 1 0 0\n").unwrap();
        let mut cerca = Cerca::default();
        cerca.mirar_al_lado(&d.join("a.obj"));
        let (j, pos) = leido(&a_glb(&d.join("a.obj"), Formato::Obj, &cerca).unwrap());
        std::fs::remove_dir_all(&d).unwrap();
        assert!((mide(&pos).1.y - 1.7).abs() < 1e-4);
        assert_eq!(j["materials"][0]["name"], "rojo");
        assert_eq!(j["materials"][0]["pbrMetallicRoughness"]["baseColorFactor"][1], 0.0);
    }

    #[test]
    fn los_rotos_dan_error() {
        let f = std::env::temp_dir().join(format!("roto{}", std::process::id()));
        for (que, b) in [(Formato::Blend, &b"BLENDER-v279"[..]), (Formato::Fbx, b"Kaydara FBX Binary  \0\x1a\0"), (Formato::Pmx, b"PMX \0\0\0\x40"), (Formato::Pmd, b"Pmd"), (Formato::Dae, b"<COLLADA>"), (Formato::Obj, b"v 1"), (Formato::Gltf, b"{}")] {
            std::fs::write(&f, b).unwrap();
            assert!(a_glb(&f, que, &Cerca::default()).is_err(), "{que:?}");
        }
        std::fs::remove_file(&f).unwrap();
    }

    #[test]
    #[ignore = "necesita modelos en MODELOS y una carpeta en SALIDA"]
    fn se_convierten() {
        let salida = PathBuf::from(std::env::var("SALIDA").unwrap());
        for m in std::env::var("MODELOS").unwrap().split('|') {
            let p = Path::new(m);
            let mut cerca = Cerca::default();
            cerca.mirar_al_lado(p);
            let antes = std::time::Instant::now();
            let nombre = p.file_name().unwrap().to_string_lossy().into_owned();
            let que = cual(&nombre, &crate::comprimidos::cabeza(p)).expect("formato");
            match a_glb(p, que, &cerca) {
                Ok(b) => {
                    println!("{nombre}: {} KB en {:?}", b.len() >> 10, antes.elapsed());
                    std::fs::write(salida.join(format!("{nombre}.glb")), b).unwrap();
                }
                Err(e) => println!("{nombre}: MAL {e:#}"),
            }
        }
    }
}
