use super::{Alfa, Caras, Escena, NO, lineal};
use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use glam::{DMat4, DQuat, DVec3, Mat4, Vec3};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
};

enum P {
    Ent(i64),
    Num(f64),
    Nums(Vec<f64>),
    Texto(Vec<u8>),
}

impl P {
    fn num(&self) -> Option<f64> {
        match self {
            P::Ent(x) => Some(*x as f64),
            P::Num(x) => Some(*x),
            _ => None,
        }
    }

    fn texto(&self) -> String {
        match self {
            P::Texto(b) => {
                let s = String::from_utf8_lossy(b);
                let s = s.split('\0').next().unwrap_or("");
                s.rsplit("::").next().unwrap_or(s).to_owned()
            }
            _ => String::new(),
        }
    }
}

#[derive(Default)]
struct Nodo {
    nombre: String,
    p: Vec<P>,
    h: Vec<Nodo>,
}

impl Nodo {
    fn hijo(&self, n: &str) -> Option<&Nodo> {
        self.h.iter().find(|x| x.nombre == n)
    }

    fn hijos<'a>(&'a self, n: &'a str) -> impl Iterator<Item = &'a Nodo> {
        self.h.iter().filter(move |x| x.nombre == n)
    }

    fn nums(&self, n: &str) -> &[f64] {
        match self.hijo(n).and_then(|x| x.p.first()) {
            Some(P::Nums(l)) => l,
            _ => &[],
        }
    }

    fn texto(&self, n: &str) -> String {
        self.hijo(n).and_then(|x| x.p.first()).map(P::texto).unwrap_or_default()
    }

    fn prop(&self, n: &str) -> Option<Vec<f64>> {
        let p = self.hijo("Properties70")?.h.iter().find(|x| x.p.first().is_some_and(|p| p.texto() == n))?;
        Some(p.p.iter().skip(4).filter_map(P::num).collect())
    }

    fn v3(&self, n: &str) -> Option<DVec3> {
        let l = self.prop(n)?;
        (l.len() >= 3).then(|| DVec3::new(l[0], l[1], l[2]))
    }

    fn matriz(&self, n: &str) -> Option<DMat4> {
        Some(DMat4::from_cols_array(self.nums(n).get(..16)?.try_into().ok()?))
    }

    fn id(&self) -> Option<i64> {
        match self.p.first() {
            Some(P::Ent(x)) => Some(*x),
            _ => None,
        }
    }
}

struct Binario<'a> {
    b: &'a [u8],
    en: usize,
    largo: bool,
}

impl Binario<'_> {
    fn trae(&mut self, n: usize) -> Result<&[u8]> {
        let r = self.b.get(self.en..self.en.saturating_add(n)).context(NO)?;
        self.en += n;
        Ok(r)
    }

    fn u32(&mut self) -> Result<usize> {
        Ok(u32::from_le_bytes(self.trae(4)?.try_into()?) as usize)
    }

    fn largo(&mut self) -> Result<usize> {
        if self.largo { Ok(u64::from_le_bytes(self.trae(8)?.try_into()?) as usize) } else { self.u32() }
    }

    fn lista(&mut self, mide: usize, como: fn(&[u8]) -> f64) -> Result<P> {
        let (n, comprimida, bytes) = (self.u32()?, self.u32()?, self.u32()?);
        ensure!(n < 200_000_000, NO);
        let d = self.trae(if comprimida == 1 { bytes } else { n * mide })?;
        let suelto;
        let d = if comprimida == 1 {
            let mut v = vec![];
            flate2::read::ZlibDecoder::new(d).take((n * mide) as u64).read_to_end(&mut v).context(NO)?;
            suelto = v;
            &suelto[..]
        } else {
            d
        };
        ensure!(d.len() == n * mide, NO);
        Ok(P::Nums(d.chunks_exact(mide).map(como).collect()))
    }

    fn nodo(&mut self, hondo: usize) -> Result<Option<Nodo>> {
        let fin = self.largo()?;
        let cuantas = self.largo()?;
        self.largo()?;
        let n = self.trae(1)?[0] as usize;
        let nombre = String::from_utf8_lossy(self.trae(n)?).into_owned();
        if fin == 0 {
            return Ok(None);
        }
        ensure!(hondo < 64 && fin <= self.b.len() && fin >= self.en, NO);
        let mut r = Nodo { nombre, ..Default::default() };
        for _ in 0..cuantas {
            let p = match self.trae(1)?[0] {
                b'Y' => P::Ent(i16::from_le_bytes(self.trae(2)?.try_into()?) as i64),
                b'C' | b'B' => P::Ent(self.trae(1)?[0] as i64),
                b'I' => P::Ent(i32::from_le_bytes(self.trae(4)?.try_into()?) as i64),
                b'L' => P::Ent(i64::from_le_bytes(self.trae(8)?.try_into()?)),
                b'F' => P::Num(f32::from_le_bytes(self.trae(4)?.try_into()?) as f64),
                b'D' => P::Num(f64::from_le_bytes(self.trae(8)?.try_into()?)),
                b'f' => self.lista(4, |b| f32::from_le_bytes(b.try_into().unwrap()) as f64)?,
                b'd' => self.lista(8, |b| f64::from_le_bytes(b.try_into().unwrap()))?,
                b'i' => self.lista(4, |b| i32::from_le_bytes(b.try_into().unwrap()) as f64)?,
                b'l' => self.lista(8, |b| i64::from_le_bytes(b.try_into().unwrap()) as f64)?,
                b'b' | b'c' => self.lista(1, |b| b[0] as f64)?,
                b'S' | b'R' => {
                    let n = self.u32()?;
                    P::Texto(self.trae(n)?.to_vec())
                }
                _ => bail!(NO),
            };
            r.p.push(p);
        }
        while self.en < fin {
            match self.nodo(hondo + 1)? {
                Some(h) => r.h.push(h),
                None => break,
            }
        }
        self.en = fin;
        Ok(Some(r))
    }
}

struct Escrito<'a> {
    b: &'a [u8],
    en: usize,
}

impl Escrito<'_> {
    fn hueco(&mut self, lineas: bool) {
        while let Some(&c) = self.b.get(self.en) {
            match c {
                b';' => self.en += self.b[self.en..].iter().position(|&c| c == b'\n').unwrap_or(self.b.len() - self.en),
                b'\n' if !lineas => return,
                c if c.is_ascii_whitespace() => self.en += 1,
                _ => return,
            }
        }
    }

    fn palabra(&mut self) -> &[u8] {
        let desde = self.en;
        self.en += self.b[desde..].iter().position(|&c| c.is_ascii_whitespace() || b",:{}\";".contains(&c)).unwrap_or(self.b.len() - desde);
        &self.b[desde..self.en]
    }

    fn valor(&mut self) -> P {
        if self.b.get(self.en) == Some(&b'"') {
            let desde = self.en + 1;
            let n = self.b[desde..].iter().position(|&c| c == b'"').unwrap_or(self.b.len() - desde);
            self.en = (desde + n + 1).min(self.b.len());
            return P::Texto(self.b[desde..desde + n].to_vec());
        }
        let w = self.palabra();
        let s = std::str::from_utf8(w).unwrap_or("");
        s.parse().map(P::Ent).or_else(|_| s.parse().map(P::Num)).unwrap_or_else(|_| P::Texto(w.to_vec()))
    }

    fn nodos(&mut self, hondo: usize) -> Result<Vec<Nodo>> {
        ensure!(hondo < 64, NO);
        let mut l = vec![];
        loop {
            self.hueco(true);
            match self.b.get(self.en) {
                None => return Ok(l),
                Some(b'}') => {
                    self.en += 1;
                    return Ok(l);
                }
                _ => {}
            }
            let antes = self.en;
            let nombre = String::from_utf8_lossy(self.palabra()).into_owned();
            self.hueco(false);
            if self.b.get(self.en) != Some(&b':') {
                self.en = self.en.max(antes + 1);
                continue;
            }
            self.en += 1;
            let mut n = Nodo { nombre, ..Default::default() };
            loop {
                self.hueco(false);
                match self.b.get(self.en) {
                    None | Some(b'\n' | b'}') => break,
                    Some(b',') => {
                        self.en += 1;
                        self.hueco(true);
                    }
                    Some(b'{') => {
                        self.en += 1;
                        n.h = self.nodos(hondo + 1)?;
                        break;
                    }
                    _ => {
                        let antes = self.en;
                        n.p.push(self.valor());
                        self.en = self.en.max(antes + 1);
                    }
                }
            }
            if matches!(n.p.first(), Some(P::Texto(t)) if t.starts_with(b"*")) && let Some(a) = n.h.iter().position(|h| h.nombre == "a") {
                n.p = vec![P::Nums(n.h.remove(a).p.iter().filter_map(P::num).collect())];
            }
            l.push(n);
        }
    }
}

fn abrir(b: &[u8]) -> Result<Nodo> {
    if !b.starts_with(b"Kaydara FBX Binary") {
        return Ok(Nodo { h: Escrito { b, en: 0 }.nodos(0)?, ..Default::default() });
    }
    let version = u32::from_le_bytes(b.get(23..27).context(NO)?.try_into()?);
    let mut l = Binario { b, en: 27, largo: version >= 7500 };
    let mut r = Nodo::default();
    while l.en < b.len() {
        match l.nodo(0)? {
            Some(n) => r.h.push(n),
            None => break,
        }
    }
    Ok(r)
}

fn girar(g: DVec3, orden: i64) -> DMat4 {
    let g = g * std::f64::consts::PI / 180.0;
    let (x, y, z) = (DQuat::from_rotation_x(g.x), DQuat::from_rotation_y(g.y), DQuat::from_rotation_z(g.z));
    DMat4::from_quat(match orden {
        1 => y * z * x,
        2 => x * z * y,
        3 => z * x * y,
        4 => y * x * z,
        5 => x * y * z,
        _ => z * y * x,
    })
}

fn local(m: &Nodo) -> DMat4 {
    let v = |n: &str| m.v3(n).unwrap_or_default();
    let mover = DMat4::from_translation;
    let orden = m.prop("RotationOrder").and_then(|x| x.first().copied()).unwrap_or(0.0) as i64;
    let (rp, sp) = (v("RotationPivot"), v("ScalingPivot"));
    mover(v("Lcl Translation"))
        * mover(v("RotationOffset"))
        * mover(rp)
        * girar(v("PreRotation"), 0)
        * girar(v("Lcl Rotation"), orden)
        * girar(v("PostRotation"), 0).inverse()
        * mover(-rp)
        * mover(v("ScalingOffset"))
        * mover(sp)
        * DMat4::from_scale(m.v3("Lcl Scaling").unwrap_or(DVec3::ONE))
        * mover(-sp)
}

fn geometrica(m: &Nodo) -> DMat4 {
    let v = |n: &str| m.v3(n).unwrap_or_default();
    DMat4::from_translation(v("GeometricTranslation")) * girar(v("GeometricRotation"), 0) * DMat4::from_scale(m.v3("GeometricScaling").unwrap_or(DVec3::ONE))
}

fn ejes(raiz: &Nodo) -> DMat4 {
    let g = raiz.hijo("GlobalSettings");
    let uno = |n: &str, si_no: f64| g.and_then(|g| g.prop(n)).and_then(|x| x.first().copied()).unwrap_or(si_no);
    let eje = |n: &str, cual: f64, signo: f64| {
        let i = uno(n, cual).clamp(0.0, 2.0) as usize;
        DVec3::from_array(std::array::from_fn(|k| if k == i { uno(&format!("{n}Sign"), signo).signum() } else { 0.0 }))
    };
    let (x, y, z) = (eje("CoordAxis", 0.0, 1.0), eje("UpAxis", 1.0, 1.0), eje("FrontAxis", 2.0, 1.0));
    let m = DMat4::from_cols(x.extend(0.0), y.extend(0.0), z.extend(0.0), glam::DVec4::W);
    if m.determinant().abs() < 0.5 { DMat4::IDENTITY } else { m.transpose() }
}

struct Mundo<'a> {
    objetos: HashMap<i64, &'a Nodo>,
    hijos: HashMap<i64, Vec<(i64, String)>>,
    padres: HashMap<i64, Vec<i64>>,
    atadura: HashMap<i64, DMat4>,
    sitios: HashMap<i64, DMat4>,
    huesos: HashMap<i64, usize>,
}

impl<'a> Mundo<'a> {
    fn de(&self, id: i64, tipo: &'static str) -> impl Iterator<Item = (i64, &'a Nodo, &str)> {
        let l = self.hijos.get(&id).map(Vec::as_slice).unwrap_or_default();
        l.iter().filter_map(move |(h, como)| Some((*h, *self.objetos.get(h).filter(|n| n.nombre == tipo)?, como.as_str())))
    }

    fn padre(&self, id: i64) -> Option<i64> {
        self.padres.get(&id)?.iter().copied().find(|p| self.objetos.get(p).is_some_and(|n| n.nombre == "Model"))
    }

    fn sitio(&mut self, id: i64, hondo: usize) -> DMat4 {
        if let Some(s) = self.sitios.get(&id) {
            return *s;
        }
        let s = self.atadura.get(&id).copied().unwrap_or_else(|| {
            let padre = self.padre(id).filter(|_| hondo < 2000).map_or(DMat4::IDENTITY, |p| self.sitio(p, hondo + 1));
            padre * local(self.objetos[&id])
        });
        self.sitios.insert(id, s);
        s
    }

    fn hueso(&mut self, id: i64, e: &mut Escena, c: DMat4, hondo: usize) -> usize {
        if let Some(&h) = self.huesos.get(&id) {
            return h;
        }
        let padre = self.padre(id).filter(|_| hondo < 2000).map(|p| self.hueso(p, e, c, hondo + 1));
        let s = c * self.sitio(id, 0);
        let nombre = self.objetos[&id].p.get(1).map(P::texto).unwrap_or_default();
        let h = e.hueso(nombre, padre, s.as_mat4());
        self.huesos.insert(id, h);
        h
    }
}

fn capa<'a>(g: &'a Nodo, nombre: &'a str, valores: &str, indices: &str, mide: usize) -> Option<impl Fn(usize, usize, usize) -> Option<&'a [f64]>> {
    let l = g.hijos(nombre).find(|l| !l.nums(valores).is_empty())?;
    let (v, i) = (l.nums(valores), l.nums(indices));
    let (como, directo) = (l.texto("MappingInformationType"), l.texto("ReferenceInformationType") == "Direct" || i.is_empty());
    Some(move |cara: usize, esquina: usize, vertice: usize| {
        let k = match como.as_str() {
            "ByPolygonVertex" => esquina,
            "ByVertice" | "ByVertex" => vertice,
            "ByPolygon" => cara,
            _ => 0,
        };
        let k = if directo { k } else { *i.get(k)? as usize };
        v.get(k * mide..(k + 1) * mide)
    })
}

fn material(w: &Mundo, id: i64, n: &Nodo, e: &mut Escena) -> usize {
    let nombre = n.p.get(1).map(P::texto).unwrap_or_default();
    let mut foto = None;
    let mut l: Vec<(i64, &Nodo, &str)> = w.de(id, "Texture").chain(w.de(id, "LayeredTexture")).collect();
    let de_color = |c: &str| {
        let c = c.to_lowercase().replace(['_', ' '], "");
        ["diffuse", "basecolor", "albedo", "maintex"].iter().any(|x| c.contains(x)) && !c.contains("rough") && !c.contains("factor")
    };
    l.sort_by_key(|x| !de_color(x.2));
    let recorta = l.iter().any(|x| x.2.to_lowercase().contains("transparen") || x.2.to_lowercase().contains("opacity"));
    let emite = |c: &str| c.to_lowercase().contains("emissi");
    for (t, x, como) in l {
        if !de_color(como) && !emite(como) || foto.is_some() {
            continue;
        }
        let (t, x) = if x.nombre == "LayeredTexture" {
            match w.de(t, "Texture").next() {
                Some(x) => (x.0, x.1),
                None => continue,
            }
        } else {
            (t, x)
        };
        let rutas = |x: &Nodo| ["RelativeFilename", "FileName", "Filename"].map(|n| x.texto(n));
        for (v, x, _) in w.de(t, "Video") {
            let dentro: Vec<u8> = x.hijo("Content").map_or(vec![], |c| match c.p.first() {
                Some(P::Texto(b)) if b.len() > 64 => {
                    let todo: Vec<u8> = c.p.iter().flat_map(|p| if let P::Texto(b) = p { b.as_slice() } else { &[] }).copied().collect();
                    if todo.iter().all(|c| c.is_ascii_alphanumeric() || b"+/=\r\n".contains(c)) {
                        let junto: Vec<u8> = todo.into_iter().filter(|c| !c.is_ascii_whitespace()).collect();
                        base64::engine::general_purpose::STANDARD.decode(junto).unwrap_or_default()
                    } else {
                        todo
                    }
                }
                _ => vec![],
            });
            if !dentro.is_empty() {
                foto = foto.or_else(|| e.foto(&format!("{v}:{}", rutas(x)[0]), &dentro));
            }
            foto = foto.or_else(|| rutas(x).iter().find_map(|r| e.foto_de(r)));
        }
        foto = foto.or_else(|| rutas(x).iter().find_map(|r| e.foto_de(r)));
    }
    let foto = foto.or_else(|| e.foto_del_material(&nombre));
    let color = ["DiffuseColor", "Maya|baseColor", "3dsMax|Parameters|base_color", "Diffuse"].iter().find_map(|x| n.v3(x)).unwrap_or(DVec3::splat(0.7));
    let color = if foto.is_some() { [1.0; 3] } else { color.to_array().map(|x| lineal(x as f32)) };
    e.material(nombre, [color[0], color[1], color[2], 1.0], foto, if recorta { Alfa::Si } else { Alfa::SiSeVe })
}

pub fn leer(b: &[u8], e: &mut Escena) -> Result<()> {
    let raiz = abrir(b)?;
    let vacio = Nodo::default();
    let objetos = raiz.hijo("Objects").unwrap_or(&vacio);
    ensure!(objetos.hijos("Model").all(|m| m.id().is_some()), "Ese .fbx es de una versión muy antigua: ábrelo con Blender y guárdalo como .glb");
    let mut w = Mundo {
        objetos: objetos.h.iter().filter_map(|n| Some((n.id()?, n))).collect(),
        hijos: HashMap::new(),
        padres: HashMap::new(),
        atadura: HashMap::new(),
        sitios: HashMap::new(),
        huesos: HashMap::new(),
    };
    for c in raiz.hijo("Connections").unwrap_or(&vacio).h.iter() {
        let (Some(P::Ent(a)), Some(P::Ent(b))) = (c.p.get(1), c.p.get(2)) else { continue };
        w.hijos.entry(*b).or_default().push((*a, c.p.get(3).map(P::texto).unwrap_or_default()));
        w.padres.entry(*a).or_default().push(*b);
    }
    let c = ejes(&raiz);
    let modelos: Vec<(i64, &Nodo)> = objetos.hijos("Model").filter_map(|m| Some((m.id()?, m))).collect();
    let piel = |w: &Mundo, g: i64| -> Vec<(i64, i64)> {
        let l: Vec<i64> = w.de(g, "Deformer").map(|x| x.0).collect();
        l.into_iter().flat_map(|s| w.de(s, "Deformer").map(|x| x.0).collect::<Vec<_>>()).filter_map(|k| Some((k, w.de(k, "Model").next()?.0))).collect()
    };
    let mut de_hueso: HashSet<i64> = modelos.iter().filter(|m| m.1.p.get(2).is_some_and(|t| ["LimbNode", "Limb", "Root"].contains(&t.texto().as_str()))).map(|m| m.0).collect();
    for &(m, _) in &modelos {
        for g in w.de(m, "Geometry").map(|x| x.0).collect::<Vec<_>>() {
            for (k, h) in piel(&w, g) {
                de_hueso.insert(h);
                if let Some(t) = w.objetos[&k].matriz("TransformLink").filter(|t| t.is_finite() && t.determinant().abs() > 1e-18) {
                    w.atadura.entry(h).or_insert(t);
                }
            }
        }
    }
    let mut hechos: HashMap<i64, usize> = HashMap::new();
    for &(m, n) in &modelos {
        if n.prop("Show").or(n.prop("Visibility")).is_some_and(|x| x.first() == Some(&0.0)) {
            continue;
        }
        let nombre = n.p.get(1).map(P::texto).unwrap_or_default().to_lowercase();
        if ["ucx_", "ubx_", "usp_", "ucp_"].iter().any(|x| nombre.starts_with(x)) || nombre.contains("outline") {
            continue;
        }
        for (gid, g) in w.de(m, "Geometry").map(|x| (x.0, x.1)).collect::<Vec<_>>() {
            let v: Vec<DVec3> = g.nums("Vertices").chunks_exact(3).map(DVec3::from_slice).collect();
            let mut caras = Caras::default();
            for &i in g.nums("PolygonVertexIndex") {
                let i = i as i64;
                caras.esquinas.push(if i < 0 { !i } else { i } as u32);
                if i < 0 {
                    caras.cerrar();
                }
            }
            if v.is_empty() || caras.cuantas() == 0 {
                continue;
            }
            let geo = geometrica(n);
            let propio = c * w.sitio(m, 0) * geo;
            caras.pos = v.iter().map(|p| propio.transform_point3(*p).as_vec3()).collect();
            caras.pesos = vec![vec![]; v.len()];
            let mut suma = vec![(DVec3::ZERO, 0.0); v.len()];
            let mut gira = propio;
            for (k, h) in piel(&w, gid) {
                let k = w.objetos[&k];
                let hueso = w.hueso(h, e, c, 0);
                let a = c * w.sitio(h, 0) * k.matriz("Transform").unwrap_or(DMat4::IDENTITY) * geo;
                for (i, p) in k.nums("Indexes").iter().zip(k.nums("Weights")) {
                    let i = *i as usize;
                    if i < v.len() && *p > 0.0 {
                        if caras.pesos.iter().all(Vec::is_empty) {
                            gira = a;
                        }
                        caras.pesos[i].push((hueso, *p as f32));
                        suma[i].0 += a.transform_point3(v[i]) * *p;
                        suma[i].1 += *p;
                    }
                }
            }
            let con_piel = suma.iter().any(|s| s.1 > 0.0);
            if con_piel {
                for (i, s) in suma.iter().enumerate() {
                    caras.pos[i] = if s.1 > 0.0 { s.0 / s.1 } else { gira.transform_point3(v[i]) }.as_vec3();
                }
            } else {
                let mut p = Some(m);
                while let Some(x) = p.filter(|x| !de_hueso.contains(x)) {
                    p = w.padre(x);
                }
                if let Some(h) = p {
                    let h = w.hueso(h, e, c, 0);
                    caras.pesos = vec![vec![(h, 1.0)]; v.len()];
                }
            }
            let a_nor = Mat4::from_mat3(gira.as_mat4().to_mat3_a_seguro());
            let (nor, uv) = (capa(g, "LayerElementNormal", "Normals", "NormalsIndex", 3), capa(g, "LayerElementUV", "UV", "UVIndex", 2));
            let de_mat = capa(g, "LayerElementMaterial", "Materials", "", 1);
            let mut normales = vec![];
            for f in 0..caras.cuantas() {
                for k in caras.tramos[f]..caras.tramos[f + 1] {
                    let x = caras.esquinas[k] as usize;
                    if let Some(uv) = &uv {
                        caras.uv.push(uv(f, k, x).map_or([0.0; 2], |u| [u[0] as f32, 1.0 - u[1] as f32]));
                    }
                    if let Some(n) = nor.as_ref().and_then(|n| n(f, k, x)) {
                        normales.push(a_nor.transform_vector3(DVec3::from_slice(n).as_vec3()));
                    }
                }
                caras.material.push(de_mat.as_ref().and_then(|m| m(f, 0, 0)).map_or(0, |m| m[0].max(0.0) as usize));
            }
            caras.nor = normales;
            let mut mats = vec![];
            for (i, x) in w.de(m, "Material").map(|x| (x.0, x.1)).collect::<Vec<_>>() {
                let i = *hechos.entry(i).or_insert_with(|| material(&w, i, x, e));
                mats.push((!e.materiales[i].nombre.to_lowercase().contains("outline")).then_some(i));
            }
            if mats.is_empty() {
                mats.push(Some(e.material("", [0.5, 0.5, 0.5, 1.0], None, Alfa::No)));
            }
            e.anadir(caras, &mats, gira.determinant() < 0.0);
        }
    }
    Ok(())
}

trait DeNormales {
    fn to_mat3_a_seguro(&self) -> glam::Mat3;
}

impl DeNormales for Mat4 {
    fn to_mat3_a_seguro(&self) -> glam::Mat3 {
        let m = glam::Mat3::from_cols(self.x_axis.truncate(), self.y_axis.truncate(), self.z_axis.truncate());
        let k = m.x_axis.length().max(m.y_axis.length()).max(m.z_axis.length()).max(1e-20);
        let m = m * (1.0 / k);
        if m.determinant().abs() < 1e-9 { glam::Mat3::from_diagonal(Vec3::ONE) } else { m.inverse().transpose() }
    }
}
