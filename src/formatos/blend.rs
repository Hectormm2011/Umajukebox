use super::{Alfa, Caras, Escena, GRANDE, NO, Pesos, TOPE};
use anyhow::{Context, Result, bail, ensure};
use glam::{EulerRot, Mat4, Quat, Vec3};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
};

const VIEJO: &str = "Ese .blend es de una versión muy antigua: ábrelo con Blender y guárdalo otra vez";

struct Campo {
    en: usize,
    tipo: usize,
    puntero: bool,
    veces: usize,
}

struct Estructura {
    tipo: usize,
    mide: usize,
    campos: HashMap<String, Campo>,
}

struct Bloque {
    que: [u8; 4],
    dna: usize,
    en: usize,
    largo: usize,
    dir: u64,
    dueno: usize,
}

struct Archivo {
    b: Vec<u8>,
    ocho: bool,
    bloques: Vec<Bloque>,
    por_dir: HashMap<(usize, u64), usize>,
    sueltos: HashMap<u64, usize>,
    tipos: Vec<String>,
    miden: Vec<usize>,
    formas: Vec<Estructura>,
    de_tipo: HashMap<usize, usize>,
}

#[derive(Clone, Copy)]
struct Cosa<'a> {
    a: &'a Archivo,
    forma: usize,
    en: usize,
    dueno: usize,
}

fn descomprimir(b: Vec<u8>) -> Result<Vec<u8>> {
    let mut r = vec![];
    if b.starts_with(b"\x1F\x8B") {
        flate2::read::MultiGzDecoder::new(&b[..]).take(TOPE).read_to_end(&mut r).context(NO)?;
    } else if b.starts_with(b"\x28\xB5\x2F\xFD") {
        let mut l = &b[..];
        while l.len() > 8 {
            if l[1..4] == *b"\x2A\x4D\x18" {
                let n = u32::from_le_bytes(l[4..8].try_into()?) as usize;
                l = l.get(8 + n..).unwrap_or(&[]);
                continue;
            }
            let d = ruzstd::decoding::StreamingDecoder::new(&mut l).ok().context(NO)?;
            d.take(TOPE).read_to_end(&mut r).context(NO)?;
            ensure!((r.len() as u64) < TOPE, GRANDE);
        }
    } else {
        return Ok(b);
    }
    Ok(r)
}

impl Archivo {
    fn abrir(b: Vec<u8>) -> Result<Self> {
        let b = descomprimir(b)?;
        ensure!(b.starts_with(b"BLENDER") && b.len() > 32, NO);
        let nuevo = b[7].is_ascii_digit();
        let (mut p, ocho) = if nuevo { (std::str::from_utf8(&b[7..9])?.parse()?, true) } else { (12, b[7] == b'-') };
        ensure!(nuevo || b[8] == b'v', VIEJO);
        let u32_ = |p: usize| b.get(p..p + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
        let u64_ = |p: usize| b.get(p..p + 8).map(|x| u64::from_le_bytes(x.try_into().unwrap()));
        let mut bloques = vec![];
        let (mut dna, mut dueno) = (None, 0);
        while let Some(que) = b.get(p..p + 4) {
            let que: [u8; 4] = que.try_into()?;
            let (d, dir, largo, cabeza) = if nuevo {
                (u32_(p + 4), u64_(p + 8), u64_(p + 16).map(|x| x as usize), 32)
            } else if ocho {
                (u32_(p + 16), u64_(p + 8), u32_(p + 4).map(|x| x as usize), 24)
            } else {
                (u32_(p + 12), u32_(p + 8).map(u64::from), u32_(p + 4).map(|x| x as usize), 20)
            };
            let (Some(d), Some(dir), Some(largo)) = (d, dir, largo) else { break };
            p += cabeza;
            if &que == b"ENDB" || largo > b.len() - p.min(b.len()) {
                break;
            }
            if &que == b"DNA1" {
                dna = Some((p, largo));
            }
            if &que != b"DATA" {
                dueno = bloques.len();
            }
            bloques.push(Bloque { que, dna: d as usize, en: p, largo, dir, dueno });
            p += largo;
        }
        let (en, largo) = dna.context(NO)?;
        let mut a = Self { por_dir: bloques.iter().enumerate().map(|(i, x)| ((x.dueno, x.dir), i)).collect(), sueltos: bloques.iter().enumerate().filter(|x| x.0 == x.1.dueno).map(|(i, x)| (x.dir, i)).collect(), b, ocho, bloques, tipos: vec![], miden: vec![], formas: vec![], de_tipo: HashMap::new() };
        a.leer_formas(en, largo).context(NO)?;
        Ok(a)
    }

    fn leer_formas(&mut self, en: usize, largo: usize) -> Option<()> {
        let d = self.b.get(en..en + largo)?;
        let u32_ = |p: usize| d.get(p..p + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()) as usize);
        let u16_ = |p: usize| d.get(p..p + 2).map(|x| u16::from_le_bytes(x.try_into().unwrap()) as usize);
        let cadenas = |p: &mut usize| {
            let n = u32_(*p + 4)?;
            *p += 8;
            let mut l = vec![];
            for _ in 0..n {
                let k = d.get(*p..)?.iter().position(|&c| c == 0)?;
                l.push(String::from_utf8_lossy(&d[*p..*p + k]).into_owned());
                *p += k + 1;
            }
            *p = p.next_multiple_of(4);
            Some(l)
        };
        let mut p = 4;
        let nombres = cadenas(&mut p)?;
        let tipos = cadenas(&mut p)?;
        p += 4;
        let miden = (0..tipos.len()).map(|i| u16_(p + 2 * i)).collect::<Option<Vec<_>>>()?;
        p = (p + 2 * tipos.len()).next_multiple_of(4);
        let n = u32_(p + 4)?;
        p += 8;
        let puntero = if self.ocho { 8 } else { 4 };
        for _ in 0..n {
            let (tipo, k) = (u16_(p)?, u16_(p + 2)?);
            p += 4;
            let (mut campos, mut en) = (HashMap::new(), 0);
            for _ in 0..k {
                let (t, n) = (u16_(p)?, nombres.get(u16_(p + 2)?)?);
                p += 4;
                let es_puntero = n.starts_with(['*', '(']);
                let veces: usize = n.split('[').skip(1).filter_map(|x| x.split(']').next()?.parse::<usize>().ok()).product();
                let corto = n.trim_start_matches(['*', '(']).split(['[', ')']).next().unwrap_or("").to_owned();
                campos.insert(corto, Campo { en, tipo: t, puntero: es_puntero, veces });
                en += veces * if es_puntero { puntero } else { *miden.get(t)? };
            }
            self.de_tipo.insert(tipo, self.formas.len());
            self.formas.push(Estructura { tipo, mide: *miden.get(tipo)?, campos });
        }
        (self.tipos, self.miden) = (tipos, miden);
        Some(())
    }

    fn bloque(&self, dir: u64, dueno: usize) -> Option<&Bloque> {
        self.bloques.get(*self.por_dir.get(&(dueno, dir)).or_else(|| self.sueltos.get(&dir)).filter(|_| dir != 0)?)
    }

    fn lee<const N: usize>(&self, en: usize) -> [u8; N] {
        self.b.get(en..en + N).map_or([0; N], |x| x.try_into().unwrap())
    }

    fn dir(&self, en: usize) -> u64 {
        if self.ocho { u64::from_le_bytes(self.lee(en)) } else { u32::from_le_bytes(self.lee(en)) as u64 }
    }

    fn en(&self, dir: u64, dueno: usize, declarado: Option<usize>) -> Option<Cosa<'_>> {
        let x = self.bloque(dir, dueno)?;
        let forma = declarado.filter(|_| x.dna == 0).unwrap_or(x.dna);
        (self.formas.get(forma)?.mide <= x.largo).then_some(Cosa { a: self, forma, en: x.en, dueno: x.dueno })
    }

    fn suelto(&self, dir: u64) -> Option<Cosa<'_>> {
        self.en(dir, usize::MAX, None)
    }
}

impl<'a> Cosa<'a> {
    fn bytes(&self, dir: u64) -> &'a [u8] {
        self.a.bloque(dir, self.dueno).map_or(&[], |x| &self.a.b[x.en..x.en + x.largo])
    }

    fn punteros(&self, n: &str) -> Vec<u64> {
        let Some(x) = self.a.bloque(self.dir(n), self.dueno) else { return vec![] };
        let k = if self.a.ocho { 8 } else { 4 };
        (0..x.largo / k).map(|i| self.a.dir(x.en + i * k)).collect()
    }

    fn todas(&self, dir: u64, tipo: &str) -> Vec<Cosa<'a>> {
        let a = self.a;
        let Some(forma) = a.formas.iter().position(|f| a.tipos[f.tipo] == tipo) else { return vec![] };
        let Some(x) = a.bloque(dir, self.dueno) else { return vec![] };
        let mide = a.formas[forma].mide.max(1);
        (0..x.largo / mide).map(|i| Cosa { a, forma, en: x.en + i * mide, dueno: self.dueno }).collect()
    }

    fn campo(&self, n: &str) -> Option<(&'a Campo, usize)> {
        let c = self.a.formas.get(self.forma)?.campos.get(n)?;
        Some((c, self.en + c.en))
    }

    fn num(&self, n: &str, i: usize) -> Option<f64> {
        let (c, en) = self.campo(n)?;
        if c.puntero || i >= c.veces {
            return None;
        }
        let (a, en) = (self.a, en + i * self.a.miden[c.tipo]);
        Some(match a.tipos[c.tipo].as_str() {
            "float" => f32::from_le_bytes(a.lee(en)) as f64,
            "double" => f64::from_le_bytes(a.lee(en)),
            "char" | "int8_t" => i8::from_le_bytes(a.lee(en)) as f64,
            "uchar" | "uint8_t" | "bool" => a.lee::<1>(en)[0] as f64,
            "short" | "int16_t" => i16::from_le_bytes(a.lee(en)) as f64,
            "ushort" | "uint16_t" => u16::from_le_bytes(a.lee(en)) as f64,
            "int" | "int32_t" | "long" => i32::from_le_bytes(a.lee(en)) as f64,
            "uint" | "uint32_t" => u32::from_le_bytes(a.lee(en)) as f64,
            "int64_t" | "uint64_t" => i64::from_le_bytes(a.lee(en)) as f64,
            _ => return None,
        })
    }

    fn ent(&self, n: &str) -> i64 {
        self.num(n, 0).unwrap_or(0.0) as i64
    }

    fn f<const N: usize>(&self, n: &str) -> Option<[f32; N]> {
        self.num(n, N - 1)?;
        Some(std::array::from_fn(|i| self.num(n, i).unwrap_or(0.0) as f32))
    }

    fn v3(&self, n: &str) -> Option<Vec3> {
        self.f::<3>(n).map(Vec3::from)
    }

    fn matriz(&self, n: &str) -> Option<Mat4> {
        self.f::<16>(n).map(|m| Mat4::from_cols_array(&m))
    }

    fn texto(&self, n: &str) -> String {
        let Some((c, en)) = self.campo(n) else { return String::new() };
        let b = if c.puntero { self.bytes(self.a.dir(en)) } else { self.a.b.get(en..en + c.veces).unwrap_or(&[]) };
        String::from_utf8_lossy(b.split(|&c| c == 0).next().unwrap_or(&[])).into_owned()
    }

    fn dir(&self, n: &str) -> u64 {
        self.campo(n).filter(|c| c.0.puntero).map_or(0, |(_, en)| self.a.dir(en))
    }

    fn a(&self, n: &str) -> Option<Cosa<'a>> {
        let (c, _) = self.campo(n)?;
        self.a.en(self.dir(n), self.dueno, self.a.de_tipo.get(&c.tipo).copied())
    }

    fn dentro(&self, n: &str) -> Option<Cosa<'a>> {
        let (c, en) = self.campo(n).filter(|c| !c.0.puntero)?;
        Some(Cosa { a: self.a, forma: *self.a.de_tipo.get(&c.tipo)?, en, dueno: self.dueno })
    }

    fn lista(&self, n: &str) -> Vec<Cosa<'a>> {
        let (mut l, mut vistos) = (vec![], HashSet::new());
        let mut x = self.dentro(n).and_then(|c| c.a("first"));
        while let Some(c) = x.filter(|c| vistos.insert(c.en)) {
            l.push(c);
            x = self.a.en(self.a.dir(c.en), c.dueno, Some(c.forma));
        }
        l
    }

    fn nombre(&self) -> String {
        self.dentro("id").map(|i| i.texto("name").chars().skip(2).collect()).unwrap_or_default()
    }

    fn tipo(&self) -> &'a str {
        self.a.formas.get(self.forma).map_or("", |f| &self.a.tipos[f.tipo])
    }
}

#[derive(Default)]
struct Malla {
    c: Caras,
    grupos: Vec<String>,
}

const PUNTO: i64 = 0;
const CARA: i64 = 2;
const ESQUINA: i64 = 3;

fn capa<'a>(m: &Cosa<'a>, donde: i64, nombre: Option<&str>, viejo: i64, nuevo: i64) -> Option<(&'a [u8], bool)> {
    let vale = |n: &str| nombre.map_or(!n.starts_with('.'), |x| x == n);
    if let Some(s) = m.dentro("attribute_storage") {
        for x in m.todas(s.dir("dna_attributes"), "Attribute").into_iter().take(s.ent("dna_attributes_num") as usize) {
            if x.ent("domain") == donde && x.ent("data_type") == nuevo && vale(&x.texto("name")) {
                return Some((m.bytes(x.a("data")?.dir("data")), x.ent("storage_type") == 1));
            }
        }
    }
    let l = m.dentro(match donde {
        PUNTO => "vdata",
        CARA => "pdata",
        _ => "ldata",
    })?;
    let capas: Vec<Cosa> = m.todas(l.dir("layers"), "CustomDataLayer").into_iter().take(l.ent("totlayer") as usize).filter(|x| x.ent("type") == viejo).collect();
    let i = if nombre.is_none() { capas.first().map_or(0, |x| x.ent("active_rnd").max(0) as usize) } else { 0 };
    let l: Vec<&Cosa> = capas.iter().filter(|x| vale(&x.texto("name"))).collect();
    l.get(i).or(l.first()).map(|x| (m.bytes(x.dir("data")), false)).filter(|x| !x.0.is_empty())
}

fn floats<const N: usize>((b, uno): (&[u8], bool), n: usize) -> Vec<[f32; N]> {
    let de = |b: &[u8]| std::array::from_fn(|i| f32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap()));
    let mut l: Vec<[f32; N]> = b.chunks_exact(4 * N).map(de).take(if uno { 1 } else { n }).collect();
    l.resize(n, if uno { l.first().copied().unwrap_or([0.0; N]) } else { [0.0; N] });
    l
}

fn enteros((b, uno): (&[u8], bool), n: usize) -> Vec<i32> {
    let mut l: Vec<i32> = b.chunks_exact(4).map(|b| i32::from_le_bytes(b.try_into().unwrap())).take(if uno { 1 } else { n }).collect();
    l.resize(n, if uno { l.first().copied().unwrap_or(0) } else { 0 });
    l
}

fn malla(m: &Cosa, o: &Cosa) -> Option<Malla> {
    let cuantos = |n: &str| usize::try_from(m.ent(n)).unwrap_or(0).min(100_000_000);
    let (nv, nf, nl) = (cuantos("totvert"), cuantos("totpoly"), cuantos("totloop"));
    if nf == 0 || nl == 0 {
        return None;
    }
    let mut c = Caras::default();
    let viejas = |campo: &str, donde: i64, que: i64, tipo: &str| {
        let l = m.todas(m.dir(campo), tipo);
        if !l.is_empty() {
            return l;
        }
        let l = m.dentro(["vdata", "", "pdata", "ldata"][donde as usize]).map_or(0, |l| {
            m.todas(l.dir("layers"), "CustomDataLayer").into_iter().find(|x| x.ent("type") == que).map_or(0, |x| x.dir("data"))
        });
        m.todas(l, tipo)
    };
    c.pos = match capa(m, PUNTO, Some("position"), 48, 7) {
        Some(l) => floats::<3>(l, nv).into_iter().map(Vec3::from).collect(),
        None => viejas("mvert", PUNTO, 0, "MVert").iter().map(|v| v.v3("co").unwrap_or_default()).collect(),
    };
    c.esquinas = match capa(m, ESQUINA, Some(".corner_vert"), 11, 3) {
        Some(l) => enteros(l, nl).into_iter().map(|x| x as u32).collect(),
        None => viejas("mloop", ESQUINA, 26, "MLoop").iter().map(|x| x.ent("v") as u32).collect(),
    };
    let tramos = m.bytes(m.dir("poly_offset_indices"));
    if tramos.len() >= 4 * (nf + 1) {
        c.tramos = enteros((tramos, false), nf + 1).into_iter().map(|x| x.max(0) as usize).collect();
        c.material = capa(m, CARA, Some("material_index"), 11, 3).map_or(vec![0; nf], |l| enteros(l, nf).into_iter().map(|x| x.max(0) as usize).collect());
        c.planas = capa(m, CARA, Some("sharp_face"), 50, 0).map_or(vec![], |(b, uno)| if uno { vec![b.first() == Some(&1); nf] } else { b.iter().map(|x| *x != 0).collect() });
    } else {
        let l = viejas("mpoly", CARA, 25, "MPoly");
        c.tramos = l.iter().map(|x| x.ent("loopstart").max(0) as usize).collect();
        c.tramos.push(l.last().map_or(0, |x| (x.ent("loopstart") + x.ent("totloop")).max(0) as usize));
        c.material = match capa(m, CARA, Some("material_index"), 11, 3) {
            Some(l) => enteros(l, nf).into_iter().map(|x| x.max(0) as usize).collect(),
            None => l.iter().map(|x| x.ent("mat_nr").max(0) as usize).collect(),
        };
        c.planas = l.iter().map(|x| x.ent("flag") & 1 == 0).collect();
    }
    if c.tramos.windows(2).any(|x| x[0] > x[1]) || c.tramos.last().is_none_or(|x| *x > c.esquinas.len()) {
        return None;
    }
    let preferida = m.texto("default_uv_map_attribute");
    let uv = Some(preferida).filter(|n| !n.is_empty()).and_then(|n| capa(m, ESQUINA, Some(&n), 49, 6)).or_else(|| capa(m, ESQUINA, None, 49, 6));
    c.uv = match uv {
        Some(l) => floats::<2>(l, nl),
        None => viejas("mloopuv", ESQUINA, 16, "MLoopUV").iter().map(|x| x.f::<2>("uv").unwrap_or_default()).collect(),
    };
    c.uv.iter_mut().for_each(|u| u[1] = 1.0 - u[1]);
    let forma = m.a.formas.iter().find(|f| m.a.tipos[f.tipo] == "MDeformWeight");
    if let Some(forma) = forma {
        let (a, b) = (forma.campos.get("def_nr")?.en, forma.campos.get("weight")?.en);
        c.pesos = viejas("dvert", PUNTO, 2, "MDeformVert").iter().map(|d| {
            m.bytes(d.dir("dw")).chunks_exact(forma.mide).take(d.ent("totweight").max(0) as usize).filter_map(|w| {
                let g = usize::try_from(i32::from_le_bytes(w[a..a + 4].try_into().unwrap())).ok()?;
                Some((g, f32::from_le_bytes(w[b..b + 4].try_into().unwrap())))
            }).collect()
        }).collect();
    }
    c.pesos.resize(c.pos.len(), vec![]);
    let grupos = [m.lista("vertex_group_names"), o.lista("defbase")].into_iter().find(|l| !l.is_empty()).unwrap_or_default();
    Some(Malla { c, grupos: grupos.iter().map(|g| g.texto("name")).collect() })
}

fn al_otro_lado(n: &str) -> Option<String> {
    for (a, b) in [(".L", ".R"), ("_L", "_R"), (".l", ".r"), ("_l", "_r"), ("-L", "-R"), ("-l", "-r")] {
        for (a, b) in [(a, b), (b, a)] {
            if let Some(x) = n.strip_suffix(a) {
                return Some(format!("{x}{b}"));
            }
            if let Some(i) = n.rfind(&format!("{a}.")) {
                return Some(format!("{}{b}{}", &n[..i], &n[i + 2..]));
            }
        }
    }
    [("Left", "Right"), ("left", "right"), ("LEFT", "RIGHT")].into_iter().find_map(|(a, b)| {
        if n.contains(a) { Some(n.replacen(a, b, 1)) } else { n.contains(b).then(|| n.replacen(b, a, 1)) }
    })
}

fn espejo(m: &mut Malla, eje: usize, por: Mat4, cambia: bool) {
    let c = &mut m.c;
    let nv = c.pos.len();
    let escala = Vec3::from_array(std::array::from_fn(|i| if i == eje { -1.0 } else { 1.0 }));
    let como = por * Mat4::from_scale(escala) * por.inverse();
    c.pos.extend_from_within(..);
    c.pos[nv..].iter_mut().for_each(|p| *p = como.transform_point3(*p));
    let otro: Vec<usize> = m.grupos.iter().enumerate().map(|(i, g)| {
        al_otro_lado(g).filter(|_| cambia).and_then(|o| m.grupos.iter().position(|x| *x == o)).unwrap_or(i)
    }).collect();
    c.pesos.extend_from_within(..);
    c.pesos[nv..].iter_mut().flatten().for_each(|p| p.0 = otro.get(p.0).copied().unwrap_or(p.0));
    let (nf, con_uv) = (c.cuantas(), c.uv.len() == c.esquinas.len());
    for f in 0..nf {
        for e in (c.tramos[f]..c.tramos[f + 1]).rev() {
            c.esquinas.push(c.esquinas[e] + nv as u32);
            if con_uv {
                c.uv.push(c.uv[e]);
            }
        }
        c.tramos.push(c.esquinas.len());
    }
    c.material.extend_from_within(..);
    c.planas.extend_from_within(..);
}

fn mezcla(l: &[(&Pesos, f32)]) -> Pesos {
    let mut r: Pesos = vec![];
    for (p, k) in l {
        for (h, w) in p.iter() {
            match r.iter_mut().find(|x| x.0 == *h) {
                Some(x) => x.1 += w * k,
                None => r.push((*h, w * k)),
            }
        }
    }
    r
}

fn suavizar(c: &Caras) -> Caras {
    let (nv, nf) = (c.pos.len(), c.cuantas());
    let con_uv = c.uv.len() == c.esquinas.len();
    let mut aristas: HashMap<(u32, u32), usize> = HashMap::new();
    let mut l: Vec<([u32; 2], Vec<usize>)> = vec![];
    let mut de_cara = vec![];
    for f in 0..nf {
        let r = c.tramos[f]..c.tramos[f + 1];
        for e in r.clone() {
            let (a, b) = (c.esquinas[e], c.esquinas[if e + 1 == r.end { r.start } else { e + 1 }]);
            let i = *aristas.entry((a.min(b), a.max(b))).or_insert_with(|| {
                l.push(([a, b], vec![]));
                l.len() - 1
            });
            l[i].1.push(f);
            de_cara.push(i);
        }
    }
    let medio = |f: usize| {
        let r = &c.esquinas[c.tramos[f]..c.tramos[f + 1]];
        r.iter().map(|&v| c.pos[v as usize]).sum::<Vec3>() / r.len().max(1) as f32
    };
    let centros: Vec<Vec3> = (0..nf).map(medio).collect();
    let mut n = Caras { pos: c.pos.clone(), pesos: c.pesos.clone(), ..Default::default() };
    let (mut de_f, mut cuantas_f) = (vec![Vec3::ZERO; nv], vec![0.0f32; nv]);
    let (mut de_a, mut cuantas_a) = (vec![Vec3::ZERO; nv], vec![0.0f32; nv]);
    let (mut borde, mut en_borde) = (vec![Vec3::ZERO; nv], vec![0.0f32; nv]);
    for f in 0..nf {
        for &v in &c.esquinas[c.tramos[f]..c.tramos[f + 1]] {
            de_f[v as usize] += centros[f];
            cuantas_f[v as usize] += 1.0;
        }
    }
    for ([a, b], caras) in &l {
        let (a, b) = (*a as usize, *b as usize);
        let m = (c.pos[a] + c.pos[b]) / 2.0;
        for v in [a, b] {
            de_a[v] += m;
            cuantas_a[v] += 1.0;
            if caras.len() != 2 {
                borde[v] += m;
                en_borde[v] += 1.0;
            }
        }
    }
    for v in 0..nv {
        let (p, k) = (c.pos[v], cuantas_f[v]);
        n.pos[v] = if k == 0.0 || en_borde[v] > 0.0 && en_borde[v] != 2.0 {
            p
        } else if en_borde[v] == 2.0 {
            (borde[v] + p * 2.0) / 4.0
        } else {
            (de_f[v] / k + de_a[v] / cuantas_a[v] * 2.0 + p * (k - 3.0)) / k
        };
    }
    for ([a, b], caras) in &l {
        let (a, b) = (*a as usize, *b as usize);
        let m = c.pos[a] + c.pos[b];
        n.pos.push(if caras.len() == 2 { (m + centros[caras[0]] + centros[caras[1]]) / 4.0 } else { m / 2.0 });
        n.pesos.push(mezcla(&[(&c.pesos[a], 0.5), (&c.pesos[b], 0.5)]));
    }
    for (f, centro) in centros.iter().enumerate() {
        let r = c.tramos[f]..c.tramos[f + 1];
        let k = r.len();
        n.pos.push(*centro);
        n.pesos.push(mezcla(&c.esquinas[r.clone()].iter().map(|&v| (&c.pesos[v as usize], 1.0 / k as f32)).collect::<Vec<_>>()));
        let medio = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let uv = |i: usize| c.uv[r.start + i % k];
        let centro_uv = if con_uv { r.clone().fold([0.0; 2], |s, e| [s[0] + c.uv[e][0] / k as f32, s[1] + c.uv[e][1] / k as f32]) } else { [0.0; 2] };
        for i in 0..k {
            let antes = (i + k - 1) % k;
            n.esquinas.extend([c.esquinas[r.start + i], (nv + de_cara[r.start + i]) as u32, (nv + l.len() + f) as u32, (nv + de_cara[r.start + antes]) as u32]);
            if con_uv {
                n.uv.extend([uv(i), medio(uv(i), uv(i + 1)), centro_uv, medio(uv(antes), uv(i))]);
            }
            n.cerrar();
            n.material.extend(c.material.get(f));
            n.planas.extend(c.planas.get(f));
        }
    }
    n
}

enum Que {
    Foto(u64),
    Color([f32; 4]),
    Nada,
}

struct Visto {
    que: Que,
    recorta: bool,
}

struct Arbol<'a> {
    nodo: Cosa<'a>,
    fuera: Option<&'a Arbol<'a>>,
}

struct Enchufe<'a> {
    e: Cosa<'a>,
    de: Option<(Cosa<'a>, Cosa<'a>)>,
}

fn enchufes<'a>(arbol: &Cosa<'a>, n: &Cosa<'a>) -> Vec<Enchufe<'a>> {
    let l = arbol.lista("links");
    n.lista("inputs").into_iter().map(|e| {
        let de = l.iter().filter_map(|x| Some((x.a("tosock")?, x))).find(|x| x.0.en == e.en).and_then(|(_, x)| Some((x.a("fromnode")?, x.a("fromsock")?)));
        Enchufe { e, de }
    }).collect()
}

fn valor(e: &Cosa) -> Option<[f32; 4]> {
    e.a("default_value")?.f::<4>("value")
}

fn mirar<'a>(arbol: Cosa<'a>, (n, sale): (Cosa<'a>, Cosa<'a>), fuera: Option<&Arbol<'a>>, hondo: usize) -> Option<Visto> {
    if hondo > 40 {
        return None;
    }
    let seguir = |x: &Enchufe<'a>| -> Option<Visto> {
        match x.de {
            Some(de) => mirar(arbol, de, fuera, hondo + 1),
            None => valor(&x.e).map(|c| Visto { que: Que::Color(c), recorta: false }),
        }
    };
    let l = enchufes(&arbol, &n);
    let en = |nombres: &[&str]| nombres.iter().find_map(|n| l.iter().find(|x| x.e.texto("identifier") == *n)).or_else(|| nombres.iter().find_map(|n| l.iter().find(|x| x.e.texto("name") == *n)));
    let idname = n.texto("idname");
    match idname.trim_start_matches("ShaderNode") {
        "TexImage" => {
            let recorta = false;
            return n.dir("id").ne(&0).then(|| Visto { que: Que::Foto(n.dir("id")), recorta });
        }
        "BsdfTransparent" | "BsdfRayPortal" | "Holdout" => return Some(Visto { que: Que::Nada, recorta: false }),
        "BsdfPrincipled" => {
            let mut v = seguir(en(&["Base Color"])?)?;
            if let Some(a) = en(&["Alpha"]) {
                let k = a.e.a("default_value").and_then(|x| x.f::<1>("value")).map_or(1.0, |x| x[0]);
                v.recorta |= a.de.is_some();
                match &mut v.que {
                    _ if a.de.is_none() && k <= 0.0 => v.que = Que::Nada,
                    Que::Color(c) if a.de.is_none() => c[3] = k,
                    _ => {}
                }
            }
            return Some(v);
        }
        "ValToRGB" => {
            if let Some(v) = en(&["Fac", "Factor"]).filter(|x| x.de.is_some()).and_then(seguir).filter(|v| matches!(v.que, Que::Foto(_))) {
                return Some(v);
            }
            let b = n.a("storage")?;
            let (c, en) = b.campo("data")?;
            let i = (b.ent("tot").clamp(1, c.veces.max(1) as i64) - 1) as usize;
            let c = Cosa { a: b.a, forma: *b.a.de_tipo.get(&c.tipo)?, en: en + i * b.a.miden[c.tipo], dueno: b.dueno };
            let v = |n: &str| c.num(n, 0).unwrap_or(0.0) as f32;
            return Some(Visto { que: Que::Color([v("r"), v("g"), v("b"), 1.0]), recorta: false });
        }
        "RGB" => return Some(Visto { que: Que::Color(valor(&n.lista("outputs").first().copied()?)?), recorta: false }),
        "Mix" | "MixRGB" | "MixShader" | "AddShader" => {
            let factor = en(&["Factor_Float", "Fac", "Factor"]);
            let por_luz = factor.and_then(|x| x.de).is_some_and(|de| hay_luz(arbol, de.0, 0));
            let (a, b) = if idname.ends_with("Shader") {
                let mut s = l.iter().filter(|x| x.e.texto("name") == "Shader");
                (s.next(), s.next())
            } else {
                (en(&["A_Color", "Color1", "A"]), en(&["B_Color", "Color2", "B"]))
            };
            let (a, b) = (a.and_then(seguir), b.and_then(seguir));
            let k = factor.filter(|x| x.de.is_none()).and_then(|x| x.e.a("default_value")).and_then(|x| x.f::<1>("value")).map(|x| x[0]);
            let nada = |v: &Option<Visto>| v.as_ref().is_some_and(|v| matches!(v.que, Que::Nada));
            if idname.ends_with("Shader") && nada(&a) != nada(&b) {
                let mut v = if nada(&a) { b } else { a }?;
                v.recorta = true;
                return Some(v);
            }
            let (mejor, peor) = if por_luz || k.is_some_and(|k| k >= 0.999) { (b, a) } else { (a, b) };
            let foto = |v: &Option<Visto>| v.as_ref().is_some_and(|v| matches!(v.que, Que::Foto(_)));
            return if foto(&peor) && !foto(&mejor) { peor } else { mejor.or(peor) };
        }
        "Group" => {
            let dentro = n.a("id")?;
            let final_ = dentro.lista("nodes").into_iter().find(|x| x.texto("idname") == "NodeGroupOutput")?;
            let sale = sale.texto("identifier");
            let s = enchufes(&dentro, &final_);
            let s = s.iter().find(|x| x.e.texto("identifier") == sale).or(s.first())?;
            let aqui = Arbol { nodo: n, fuera: None };
            let arriba = Arbol { nodo: arbol, fuera: None };
            let v = s.de.and_then(|de| mirar(dentro, de, Some(&Arbol { nodo: aqui.nodo, fuera: Some(&arriba) }), hondo + 1));
            if v.as_ref().is_some_and(|v| !matches!(v.que, Que::Color(_))) {
                return v;
            }
            let color = |x: &&Enchufe| x.de.is_some() && !x.e.texto("name").to_lowercase().contains("normal");
            return l.iter().filter(color).filter_map(seguir).find(|v| matches!(v.que, Que::Foto(_))).or(v);
        }
        _ if idname == "NodeGroupInput" => {
            let f = fuera?;
            let arriba = f.fuera?.nodo;
            let cual = sale.texto("identifier");
            let l = enchufes(&arriba, &f.nodo);
            let x = l.iter().find(|x| x.e.texto("identifier") == cual)?;
            return match x.de {
                Some(de) => mirar(arriba, de, None, hondo + 1),
                None => valor(&x.e).map(|c| Visto { que: Que::Color(c), recorta: false }),
            };
        }
        _ => {}
    }
    if let Some(x) = en(&["Color", "Base Color", "Image", "Shader", "Input", "Emission Color"]) && let Some(v) = seguir(x) {
        return Some(v);
    }
    let sobra = ["Normal", "Vector", "Roughness", "Fac", "Factor", "Strength", "Scale", "Tangent", "Weight"];
    l.iter().filter(|x| x.de.is_some() && !sobra.contains(&x.e.texto("name").as_str())).find_map(seguir)
}

fn hay_luz<'a>(arbol: Cosa<'a>, n: Cosa<'a>, hondo: usize) -> bool {
    ["ShaderNodeShaderToRGB", "ShaderNodeNewGeometry", "ShaderNodeLightFalloff"].contains(&n.texto("idname").as_str())
        || hondo < 12 && enchufes(&arbol, &n).iter().filter_map(|x| x.de).any(|de| hay_luz(arbol, de.0, hondo + 1))
}

fn foto(a: &Archivo, dir: u64, e: &mut Escena) -> Option<usize> {
    let i = a.suelto(dir).filter(|i| i.tipo() == "Image")?;
    let ruta = [i.texto("name"), i.texto("filepath")].into_iter().find(|x| !x.is_empty()).unwrap_or_default().replace("<UDIM>", "1001");
    let p = i.lista("packedfiles").first().and_then(|p| p.a("packedfile")).or(i.a("packedfile"));
    if let Some(p) = p {
        let b = p.bytes(p.dir("data"));
        let clave = format!("{dir}:{ruta}");
        let f = e.foto(&clave, &b[..b.len().min(p.ent("size").max(0) as usize)]);
        if f.is_some() {
            return f;
        }
    }
    e.foto_de(&ruta).or_else(|| e.foto_de(&i.nombre()))
}

fn material(a: &Archivo, m: &Cosa, e: &mut Escena) -> Option<usize> {
    let nombre = m.nombre();
    if ["outline", "contorno", "アウトライン"].iter().any(|x| nombre.to_lowercase().contains(x)) {
        return None;
    }
    let gris = |c: Option<[f32; 3]>| c.map_or([0.6, 0.6, 0.6, 1.0], |c| [c[0], c[1], c[2], 1.0]);
    let arbol = m.a("nodetree").filter(|_| m.num("use_nodes", 0) != Some(0.0) || a.tipos.iter().any(|t| t == "AttributeStorage"));
    let mut visto = None;
    if let Some(t) = arbol {
        let nodos = t.lista("nodes");
        let finales: Vec<&Cosa> = nodos.iter().filter(|n| n.texto("idname") == "ShaderNodeOutputMaterial").collect();
        let f = finales.iter().find(|n| n.ent("flag") & 64 != 0).or(finales.first());
        visto = f.and_then(|f| enchufes(&t, f).into_iter().find(|x| x.e.texto("name") == "Surface")?.de).and_then(|de| mirar(t, de, None, 0));
        if visto.is_none() {
            let otra = nodos.iter().find(|n| n.texto("idname") == "ShaderNodeTexImage" && n.dir("id") != 0);
            visto = otra.map(|n| Visto { que: Que::Foto(n.dir("id")), recorta: false });
        }
    }
    let visto = visto.unwrap_or(Visto { que: Que::Color(gris(Some([m.num("r", 0), m.num("g", 0), m.num("b", 0)].map(|x| x.unwrap_or(0.6) as f32)))), recorta: false });
    let alfa = if visto.recorta { Alfa::Si } else { Alfa::No };
    match visto.que {
        Que::Nada => None,
        Que::Color(c) => Some(match e.foto_del_material(&nombre) {
            Some(f) => e.material(nombre, [1.0; 4], Some(f), Alfa::SiSeVe),
            None => e.material(nombre, c, None, if c[3] < 0.99 { Alfa::Si } else { Alfa::No }),
        }),
        Que::Foto(d) => Some(match foto(a, d, e).or_else(|| e.foto_del_material(&nombre)) {
            Some(f) => e.material(nombre, [1.0; 4], Some(f), alfa),
            None => e.material(nombre, [0.6, 0.6, 0.6, 1.0], None, Alfa::No),
        }),
    }
}

fn euler(g: Vec3, orden: i64) -> Quat {
    let (x, y, z) = (Quat::from_rotation_x(g.x), Quat::from_rotation_y(g.y), Quat::from_rotation_z(g.z));
    match orden {
        2 => y * z * x,
        3 => z * x * y,
        4 => x * z * y,
        5 => y * x * z,
        6 => x * y * z,
        _ => Quat::from_euler(EulerRot::ZYX, g.z, g.y, g.x),
    }
}

fn propia(o: &Cosa) -> Mat4 {
    let v = |n: &str| o.v3(n).unwrap_or_default();
    let quat = |n: &str| o.f::<4>(n).map(|q| Quat::from_xyzw(q[1], q[2], q[3], q[0])).filter(|q| q.length_squared() > 1e-8).map_or(Quat::IDENTITY, Quat::normalize);
    let eje = |e: &str, a: &str| v(e).try_normalize().map_or(Quat::IDENTITY, |e| Quat::from_axis_angle(e, o.f::<1>(a).unwrap_or_default()[0]));
    let orden = o.ent("rotmode");
    let r = match orden {
        0 => quat("dquat") * quat("quat"),
        -1 => eje("drotAxis", "drotAngle") * eje("rotAxis", "rotAngle"),
        _ => euler(v("drot"), orden) * euler(v("rot"), orden),
    };
    let s = v("size") * o.v3("dscale").unwrap_or(Vec3::ONE);
    Mat4::from_scale_rotation_translation(s, r, v("loc") + v("dloc"))
}

struct Mundo<'a> {
    objetos: HashMap<u64, Cosa<'a>>,
    sitios: HashMap<u64, Mat4>,
    armaduras: HashMap<u64, HashMap<String, usize>>,
    ejes: Mat4,
}

fn huesos<'a>(arm: &Cosa<'a>) -> Vec<(Cosa<'a>, Option<usize>)> {
    let mut l: Vec<(Cosa, Option<usize>)> = arm.lista("bonebase").into_iter().map(|b| (b, None)).collect();
    let mut i = 0;
    while i < l.len() && l.len() < 100_000 {
        l.extend(l[i].0.lista("childbase").into_iter().map(|b| (b, Some(i))));
        i += 1;
    }
    l
}

impl<'a> Mundo<'a> {
    fn sitio(&mut self, dir: u64, hondo: usize) -> Mat4 {
        if let Some(s) = self.sitios.get(&dir) {
            return *s;
        }
        let Some(o) = self.objetos.get(&dir).copied() else { return Mat4::IDENTITY };
        let mut m = propia(&o);
        let padre = o.dir("parent");
        if hondo < 200 && self.objetos.contains_key(&padre) {
            m = o.matriz("parentinv").unwrap_or(Mat4::IDENTITY) * m;
            if o.ent("partype") & 15 == 7 {
                let b = self.objetos[&padre].a("data").and_then(|a| huesos(&a).into_iter().find(|b| b.0.texto("name") == o.texto("parsubstr")));
                if let Some((b, _)) = b {
                    let largo = b.v3("arm_head").unwrap_or_default().distance(b.v3("arm_tail").unwrap_or_default());
                    m = b.matriz("arm_mat").unwrap_or(Mat4::IDENTITY) * Mat4::from_translation(Vec3::Y * largo) * m;
                }
            }
            m = self.sitio(padre, hondo + 1) * m;
        }
        self.sitios.insert(dir, m);
        m
    }

    fn armadura(&mut self, dir: u64, e: &mut Escena) -> HashMap<String, usize> {
        if let Some(a) = self.armaduras.get(&dir) {
            return a.clone();
        }
        let l = self.objetos.get(&dir).and_then(|o| o.a("data")).map_or(vec![], |a| huesos(&a));
        let mundo = self.ejes * self.sitio(dir, 0);
        let nombres: Vec<String> = l.iter().map(|b| b.0.texto("name")).collect();
        let por_nombre: HashMap<&str, usize> = nombres.iter().enumerate().map(|(i, n)| (n.as_str(), i)).collect();
        let de_rigify = nombres.iter().filter(|n| n.starts_with("DEF-")).count() > 8 && nombres.iter().any(|n| n.starts_with("ORG-") || n.starts_with("MCH-"));
        let gemelo = |i: usize| {
            let n = &nombres[i];
            let corto = ["ORG-", "MCH-"].iter().find_map(|p| n.strip_prefix(p)).unwrap_or(n);
            por_nombre.get(format!("DEF-{corto}").as_str()).copied()
        };
        let sube = |mut p: Option<usize>, yo: usize| {
            while let Some(i) = p {
                if nombres[i].starts_with("DEF-") {
                    return Some(i);
                }
                if let Some(g) = gemelo(i).filter(|g| *g != yo) {
                    return Some(g);
                }
                p = l[i].1;
            }
            None
        };
        let padre: Vec<Option<usize>> = (0..l.len()).map(|i| if de_rigify { sube(l[i].1, i) } else { l[i].1 }).collect();
        let vuelta = |i: usize| {
            let (mut p, mut n) = (padre[i], 0);
            while let Some(x) = p.filter(|_| n <= l.len()) {
                (p, n) = (padre[x], n + 1);
            }
            n > l.len()
        };
        let mut suyos: Vec<Option<usize>> = vec![None; l.len()];
        for (i, (b, _)) in l.iter().enumerate().filter(|(i, _)| !de_rigify || nombres[*i].starts_with("DEF-")) {
            suyos[i] = Some(e.hueso(nombres[i].clone(), None, mundo * b.matriz("arm_mat").unwrap_or(Mat4::IDENTITY)));
        }
        for i in 0..l.len() {
            if let Some(h) = suyos[i].filter(|_| !vuelta(i)) {
                e.huesos[h].padre = padre[i].and_then(|p| suyos[p]);
            }
        }
        let mut r = HashMap::new();
        for (i, (b, _)) in l.iter().enumerate() {
            let h = suyos[i].or_else(|| suyos[gemelo(i).or(sube(l[i].1, usize::MAX))?]);
            if let Some(h) = h.filter(|_| b.ent("flag") & (1 << 12) == 0) {
                r.insert(nombres[i].clone(), h);
            }
        }
        self.armaduras.insert(dir, r.clone());
        r
    }
}

fn a_la_vista(a: &Archivo) -> Option<HashSet<u64>> {
    let g = a.bloques.iter().find(|x| &x.que == b"GLOB").map(|x| Cosa { a, forma: x.dna, en: x.en, dueno: x.dueno });
    let escena = g.and_then(|g| g.a("curscene")).or(a.bloques.iter().find(|x| &x.que == b"SC\0\0").and_then(|x| a.suelto(x.dir)))?;
    let capa = g.and_then(|g| g.a("cur_view_layer")).filter(|c| c.tipo() == "ViewLayer").or(escena.lista("view_layers").first().copied());
    let bases = capa.map(|c| c.lista("object_bases")).filter(|l| !l.is_empty());
    let nuevas = bases.is_some();
    let l = bases.unwrap_or_else(|| escena.lista("base"));
    (!l.is_empty()).then(|| l.iter().filter(|b| !nuevas || b.ent("flag") & (1 << 8) == 0).map(|b| b.dir("object")).collect())
}

pub fn leer(b: Vec<u8>, e: &mut Escena) -> Result<()> {
    let a = Archivo::abrir(b)?;
    let objetos: HashMap<u64, Cosa> = a.bloques.iter().filter(|x| &x.que == b"OB\0\0").filter_map(|x| Some((x.dir, a.suelto(x.dir)?))).collect();
    let mut orden: Vec<u64> = a.bloques.iter().filter(|x| &x.que == b"OB\0\0").map(|x| x.dir).collect();
    let formas: HashSet<u64> = objetos.values().filter_map(|o| o.a("pose")).flat_map(|p| p.lista("chanbase")).map(|c| c.dir("custom")).collect();
    let se_ve = a_la_vista(&a);
    let es_malla = |d: &u64| {
        let o = &objetos[d];
        let n = o.nombre().to_lowercase();
        o.ent("type") == 1 && !formas.contains(d) && !n.starts_with("wgt-") && !n.contains("outline")
    };
    orden.retain(|d| objetos.contains_key(d) && es_malla(d));
    let visibles: Vec<u64> = orden.iter().copied().filter(|d| {
        let o = &objetos[d];
        se_ve.as_ref().is_none_or(|s| s.contains(d)) && o.ent("restrictflag") & 4 == 0 && ![1, 2].contains(&o.ent("dt"))
    }).collect();
    let orden = if visibles.is_empty() { orden } else { visibles };
    let mut w = Mundo { objetos, sitios: HashMap::new(), armaduras: HashMap::new(), ejes: Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2) };
    let mut hechos: HashMap<u64, Option<usize>> = HashMap::new();
    for d in orden {
        let o = w.objetos[&d];
        let Some(m) = o.a("data").filter(|m| m.tipo() == "Mesh") else { continue };
        if m.campo("totpoly").is_none() {
            bail!(VIEJO);
        }
        let Some(mut x) = malla(&m, &o) else { continue };
        let mundo = w.ejes * w.sitio(d, 0);
        let mut arm = (o.ent("partype") & 15 == 4).then(|| o.dir("parent"));
        for q in o.lista("modifiers") {
            let modo = q.dentro("modifier").map_or(0, |x| x.ent("mode"));
            if modo & 3 == 0 {
                continue;
            }
            match q.tipo() {
                "ArmatureModifierData" => arm = Some(q.dir("object")).filter(|d| *d != 0).or(arm),
                "MirrorModifierData" => {
                    let que = q.ent("flag");
                    let otro = q.dir("mirror_ob");
                    let por = if w.objetos.contains_key(&otro) { w.sitio(d, 0).inverse() * w.sitio(otro, 0) } else { Mat4::IDENTITY };
                    for eje in (0..3).filter(|i| que & (8 << i) != 0) {
                        if x.c.pos.len() < 2_000_000 {
                            espejo(&mut x, eje, por, que & 64 != 0);
                        }
                    }
                }
                "SubsurfModifierData" if q.ent("subdivType") == 0 => {
                    for _ in 0..q.ent("levels").clamp(1, 2) {
                        let sano = x.c.esquinas.iter().all(|&v| (v as usize) < x.c.pos.len());
                        if sano && x.c.cuantas() < 15_000 {
                            x.c = suavizar(&x.c);
                        }
                    }
                }
                _ => {}
            }
        }
        x.c.pos.iter_mut().for_each(|p| *p = mundo.transform_point3(*p));
        if let Some(arm) = arm {
            let suyos = w.armadura(arm, e);
            let de: Vec<Option<usize>> = x.grupos.iter().map(|g| suyos.get(g).copied()).collect();
            x.c.pesos.iter_mut().for_each(|p| *p = p.iter().filter_map(|(g, k)| Some(((*de.get(*g)?)?, *k))).collect());
        } else {
            x.c.pesos.clear();
        }
        if x.c.pesos.iter().all(Vec::is_empty) {
            let (mut p, mut pasos) = (Some(o), 0);
            while let Some(y) = p.filter(|y| y.ent("partype") & 15 != 7 && pasos < 200) {
                (p, pasos) = (w.objetos.get(&y.dir("parent")).copied(), pasos + 1);
            }
            let h = p.and_then(|y| w.armadura(y.dir("parent"), e).get(&y.texto("parsubstr")).copied());
            x.c.pesos = h.map_or(vec![], |h| vec![vec![(h, 1.0)]; x.c.pos.len()]);
        }
        let (del_objeto, de_malla) = (o.punteros("mat"), m.punteros("mat"));
        let cuales = o.bytes(o.dir("matbits"));
        let n = del_objeto.len().max(de_malla.len()).max(1);
        let mut mats = vec![];
        for i in 0..n {
            let l = if cuales.get(i).is_some_and(|x| *x != 0) { &del_objeto } else { &de_malla };
            let dir = l.get(i).copied().unwrap_or(0);
            let Some(m) = a.suelto(dir).filter(|m| m.tipo() == "Material") else {
                mats.push(Some(*hechos.entry(0).or_insert_with(|| Some(e.material("", [0.6, 0.6, 0.6, 1.0], None, Alfa::No)))).flatten());
                continue;
            };
            if !hechos.contains_key(&dir) {
                let x = material(&a, &m, e);
                hechos.insert(dir, x);
            }
            mats.push(hechos[&dir]);
        }
        e.anadir(x.c, &mats, mundo.determinant() < 0.0);
    }
    Ok(())
}
