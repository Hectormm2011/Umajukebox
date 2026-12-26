use super::{Alfa, Caras, Escena, NO, lineal};
use anyhow::{Context, Result, ensure};
use encoding_rs::{SHIFT_JIS, UTF_16LE};
use glam::{Mat4, Vec3};

struct Lector<'a> {
    b: &'a [u8],
}

impl<'a> Lector<'a> {
    fn trae(&mut self, n: usize) -> Result<&'a [u8]> {
        let (a, b) = self.b.split_at_checked(n).context(NO)?;
        self.b = b;
        Ok(a)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.trae(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.trae(2)?.try_into()?))
    }
    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.trae(4)?.try_into()?))
    }
    fn cuantos(&mut self, mide: usize) -> Result<usize> {
        let n = self.i32()? as usize;
        ensure!(n.saturating_mul(mide) <= self.b.len(), NO);
        Ok(n)
    }
    fn f(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.trae(4)?.try_into()?))
    }
    fn v(&mut self) -> Result<Vec3> {
        Ok(Vec3::new(self.f()?, self.f()?, self.f()?))
    }
    fn punto(&mut self) -> Result<Vec3> {
        Ok(self.v()? * Vec3::new(1.0, 1.0, -1.0))
    }
    fn indice(&mut self, mide: u8) -> Result<i32> {
        Ok(match mide {
            1 => self.u8()? as i8 as i32,
            2 => self.u16()? as i16 as i32,
            _ => self.i32()?,
        })
    }
    fn vertice(&mut self, mide: u8) -> Result<u32> {
        Ok(match mide {
            1 => self.u8()? as u32,
            2 => self.u16()? as u32,
            _ => self.i32()? as u32,
        })
    }
    fn texto(&mut self, utf8: bool) -> Result<String> {
        let n = self.cuantos(1)?;
        let b = self.trae(n)?;
        Ok(if utf8 { String::from_utf8_lossy(b).into_owned() } else { UTF_16LE.decode_without_bom_handling(b).0.into_owned() })
    }
    fn sjis(&mut self, n: usize) -> Result<String> {
        let b = self.trae(n)?;
        let b = &b[..b.iter().position(|&c| c == 0).unwrap_or(n)];
        Ok(SHIFT_JIS.decode_without_bom_handling(b).0.into_owned())
    }
}

struct Tramo {
    nombre: String,
    color: [f32; 4],
    foto: String,
    esquinas: usize,
}

struct H {
    nombre: String,
    padre: i32,
    en: Vec3,
    copia: Option<usize>,
}

fn montar(e: &mut Escena, mut c: Caras, tramos: Vec<Tramo>, mut huesos: Vec<H>, nor: &[Vec3], uv: &[[f32; 2]]) -> Result<()> {
    let n = huesos.len();
    for i in 0..n {
        let Some(d) = huesos[i].copia.filter(|&d| d < n && d != i && huesos[d].en.distance(huesos[i].en) < 0.01) else { continue };
        let mut p = Some(d);
        let mut pasos = 0;
        while let Some(x) = p.filter(|&x| x != i && pasos <= n) {
            pasos += 1;
            p = usize::try_from(huesos[x].padre).ok().filter(|&x| x < n);
        }
        if p.is_none() {
            huesos[i].padre = d as i32;
        }
    }
    for (i, h) in huesos.iter().enumerate() {
        let padre = usize::try_from(h.padre).ok().filter(|&p| p < n && p != i);
        e.hueso(h.nombre.clone(), padre, Mat4::from_translation(h.en));
    }
    for i in 0..n {
        let (mut p, mut pasos) = (e.huesos[i].padre, 0);
        while let Some(x) = p {
            pasos += 1;
            ensure!(pasos <= n, NO);
            p = e.huesos[x].padre;
        }
    }
    for t in c.esquinas.chunks_exact_mut(3) {
        t.swap(1, 2);
    }
    ensure!(c.esquinas.iter().all(|&v| (v as usize) < c.pos.len()), NO);
    c.nor = c.esquinas.iter().map(|&v| nor[v as usize]).collect();
    c.uv = c.esquinas.iter().map(|&v| uv[v as usize]).collect();
    c.pesos.iter_mut().for_each(|p| p.retain(|x| x.0 < n));
    let mut mats = vec![];
    for (i, t) in tramos.into_iter().enumerate() {
        c.material.extend(std::iter::repeat_n(i, t.esquinas / 3));
        let foto = e.foto_de(&t.foto);
        let [r, g, b, a] = t.color;
        let color = if foto.is_some() { [1.0, 1.0, 1.0, a] } else { [lineal(r), lineal(g), lineal(b), a] };
        mats.push((a > 0.01).then(|| e.material(t.nombre, color, foto, Alfa::Si)));
    }
    e.anadir(c, &mats, false);
    Ok(())
}

fn color(difuso: Vec3, ambiente: Vec3, alfa: f32) -> [f32; 4] {
    (difuso * 0.6 + ambiente).min(Vec3::ONE).extend(alfa).to_array()
}

pub fn leer_pmx(b: &[u8], e: &mut Escena) -> Result<()> {
    let mut l = Lector { b };
    l.trae(4)?;
    let version = l.f()?;
    let n = l.u8()? as usize;
    let g = l.trae(n)?;
    ensure!(n >= 8 && (2.0..3.0).contains(&version), NO);
    let (utf8, mas_uv, de_v, de_foto, de_hueso) = (g[0] == 1, g[1] as usize, g[2], g[3], g[5]);
    for _ in 0..4 {
        l.texto(utf8)?;
    }
    let n = l.cuantos(37)?;
    let (mut c, mut nor, mut uv) = (Caras::default(), Vec::with_capacity(n), Vec::with_capacity(n));
    for _ in 0..n {
        c.pos.push(l.punto()?);
        nor.push(l.punto()?);
        uv.push([l.f()?, l.f()?]);
        l.trae(16 * mas_uv)?;
        let tipo = l.u8()?;
        let cuantos = match tipo {
            0 => 1,
            1 | 3 => 2,
            _ => 4,
        };
        let mut h = vec![];
        for _ in 0..cuantos {
            h.push(l.indice(de_hueso)?);
        }
        let p = match cuantos {
            1 => vec![1.0],
            2 => {
                let p = l.f()?;
                vec![p, 1.0 - p]
            }
            _ => vec![l.f()?, l.f()?, l.f()?, l.f()?],
        };
        if tipo == 3 {
            l.trae(36)?;
        }
        l.f()?;
        c.pesos.push(h.into_iter().zip(p).filter_map(|(h, p)| Some((usize::try_from(h).ok()?, p))).collect());
    }
    let n = l.cuantos(1)?;
    let mut indices = Vec::with_capacity(n);
    for _ in 0..n {
        indices.push(l.vertice(de_v)?);
    }
    let c = Caras { pos: c.pos, pesos: c.pesos, ..Caras::triangulos(indices) };
    let mut fotos = vec![];
    for _ in 0..l.cuantos(4)? {
        fotos.push(l.texto(utf8)?);
    }
    let mut tramos = vec![];
    for _ in 0..l.cuantos(4)? {
        let nombre = l.texto(utf8)?;
        l.texto(utf8)?;
        let (d, a) = (l.v()?, l.f()?);
        l.trae(16)?;
        let ambiente = l.v()?;
        l.trae(1 + 16 + 4)?;
        let foto = l.indice(de_foto)?;
        l.indice(de_foto)?;
        l.u8()?;
        if l.u8()? == 0 {
            l.indice(de_foto)?;
        } else {
            l.u8()?;
        }
        l.texto(utf8)?;
        let foto = usize::try_from(foto).ok().and_then(|i| fotos.get(i)).cloned().unwrap_or_default();
        tramos.push(Tramo { nombre, color: color(d, ambiente, a), foto, esquinas: l.i32()?.max(0) as usize });
    }
    let mut huesos = vec![];
    for _ in 0..l.cuantos(12)? {
        let nombre = l.texto(utf8)?;
        l.texto(utf8)?;
        let (en, padre) = (l.punto()?, l.indice(de_hueso)?);
        l.i32()?;
        let que = l.u16()?;
        if que & 1 != 0 { l.indice(de_hueso)?; } else { l.v()?; }
        let mut copia = None;
        if que & 0x300 != 0 {
            let (de, cuanto) = (l.indice(de_hueso)?, l.f()?);
            copia = usize::try_from(de).ok().filter(|_| que & 0x100 != 0 && (cuanto - 1.0).abs() < 1e-3);
        }
        if que & 0x400 != 0 { l.trae(12)?; }
        if que & 0x800 != 0 { l.trae(24)?; }
        if que & 0x2000 != 0 { l.i32()?; }
        if que & 0x20 != 0 {
            l.indice(de_hueso)?;
            l.trae(8)?;
            for _ in 0..l.cuantos(2)? {
                l.indice(de_hueso)?;
                if l.u8()? != 0 { l.trae(24)?; }
            }
        }
        huesos.push(H { nombre, padre, en, copia });
    }
    montar(e, c, tramos, huesos, &nor, &uv)
}

pub fn leer_pmd(b: &[u8], e: &mut Escena) -> Result<()> {
    let mut l = Lector { b };
    l.trae(7 + 20 + 256)?;
    let n = l.cuantos(38)?;
    let (mut c, mut nor, mut uv) = (Caras::default(), vec![], vec![]);
    for _ in 0..n {
        c.pos.push(l.punto()?);
        nor.push(l.punto()?);
        uv.push([l.f()?, l.f()?]);
        let (a, b, p) = (l.u16()? as usize, l.u16()? as usize, l.u8()? as f32 / 100.0);
        l.u8()?;
        c.pesos.push(vec![(a, p), (b, 1.0 - p)]);
    }
    let n = l.cuantos(2)?;
    let mut indices = Vec::with_capacity(n);
    for _ in 0..n {
        indices.push(l.u16()? as u32);
    }
    let c = Caras { pos: c.pos, pesos: c.pesos, ..Caras::triangulos(indices) };
    let mut tramos = vec![];
    for i in 0..l.cuantos(70)? {
        let (d, a) = (l.v()?, l.f()?);
        l.trae(16)?;
        let ambiente = l.v()?;
        l.trae(2)?;
        let esquinas = l.i32()?.max(0) as usize;
        let foto = l.sjis(20)?;
        let foto = foto.split('*').find(|f| ![".sph", ".spa"].iter().any(|x| f.to_lowercase().ends_with(x))).unwrap_or("").to_owned();
        tramos.push(Tramo { nombre: format!("{i}"), color: color(d, ambiente, a), foto, esquinas });
    }
    let mut huesos = vec![];
    for _ in 0..l.u16()? {
        let (nombre, padre) = (l.sjis(20)?, l.u16()?);
        l.trae(2 + 1 + 2)?;
        huesos.push(H { nombre, padre: if padre == u16::MAX { -1 } else { padre as i32 }, en: l.punto()?, copia: None });
    }
    montar(e, c, tramos, huesos, &nor, &uv)
}
