//! La música del juego, leída directamente de sus archivos: CRI HCA 2.0 y 3.0 dentro de un .awb.
//! Se descodifica según suena, trama a trama (1024 muestras), así que no hace falta guardarla en otro formato.

use anyhow::{Context, Result, bail, ensure};
use rodio::{ChannelCount, SampleRate, Source, source::SeekError};
use std::{f32::consts::PI, path::Path, sync::{Arc, LazyLock}, time::Duration};

const CLAVE: u64 = 75923756697503;
const TRAMA: usize = 1024;
const BITS: [usize; 16] = [0, 2, 3, 3, 4, 4, 4, 4, 5, 6, 7, 8, 9, 10, 11, 12];
/// Primera mitad de la ventana de la transformada; la otra se deduce, porque los cuadrados suman 1.
#[rustfmt::skip]
const VENTANA: [f32; 64] = [
    0.0006905341, 0.00197623, 0.003673861, 0.005724241, 0.008096701, 0.0107732, 0.0137425, 0.0169979,
    0.0205353, 0.02435291, 0.02845051, 0.0328291, 0.03749061, 0.04243791, 0.04767441, 0.05320431,
    0.05903212, 0.06516291, 0.07160202, 0.07835521, 0.08542852, 0.09282802, 0.10056, 0.108631,
    0.117048, 0.125817, 0.134944, 0.144437, 0.1543, 0.164539, 0.175161, 0.186169,
    0.197569, 0.209363, 0.221555, 0.234145, 0.247136, 0.2605261, 0.274313, 0.2884931,
    0.3030621, 0.3180121, 0.3333331, 0.3490151, 0.3650441, 0.3814031, 0.3980731, 0.4150341,
    0.4322601, 0.4497251, 0.4674001, 0.4852511, 0.5032451, 0.5213441, 0.5395091, 0.5576981,
    0.5758691, 0.5939781, 0.6119811, 0.6298312, 0.6474861, 0.6649001, 0.6820311, 0.6988381,
];

struct Tablas {
    escala: [f32; 64],
    paso: [f32; 16],
    resolucion: [u8; 66],
    /// Los coeficientes pequeños van con códigos de longitud variable: [resolución][bits leídos] -> (longitud, valor)
    codigos: [[(u8, i8); 16]; 8],
    ventana: [f32; 128],
    dct: Vec<[f32; 128]>,
}

static TABLAS: LazyLock<Tablas> = LazyLock::new(|| {
    let mut resolucion = [0; 66];
    let tramos = [(14, 6), (13, 6), (12, 6), (11, 6), (10, 7), (9, 6), (8, 6), (7, 1), (6, 2), (5, 1), (4, 3), (3, 3), (2, 4), (1, 9)];
    let todos = tramos.iter().flat_map(|&(v, n)| std::iter::repeat_n(v, n));
    resolucion.iter_mut().zip(todos).for_each(|(a, b)| *a = b);
    let mut codigos = [[(0, 0); 16]; 8];
    for (r, fila) in codigos.iter_mut().enumerate() {
        let mut l = vec![(if r == 0 { 0 } else if r == 1 { 1 } else if r <= 3 { 2 } else { 3 }, 0)];
        for m in 1..=r as i8 {
            let largo = match r {
                1 => 2,
                2 => 1 + m as u8,
                _ if m <= [3, 3, 2, 1, 0][r - 3] => 3,
                _ => 4,
            };
            l.extend([(largo, m), (largo, -m)]);
        }
        let lleno = l.iter().flat_map(|&c| std::iter::repeat_n(c, 1 << (BITS[r] - c.0 as usize)));
        fila.iter_mut().zip(lleno).for_each(|(a, b)| *a = b);
    }
    Tablas {
        escala: std::array::from_fn(|i| 128f32.sqrt() * 2f32.powf(53.0 / 128.0 * (i as f32 - 63.0))),
        paso: std::array::from_fn(|r| match r {
            0 => 1.0,
            1..8 => 2.0 / (2 * r + 1) as f32,
            _ => 2.0 / ((1 << (r - 3)) - 1) as f32,
        }),
        resolucion,
        codigos,
        ventana: std::array::from_fn(|i| if i < 64 { VENTANA[i] } else { (1.0 - VENTANA[127 - i].powi(2)).sqrt() }),
        dct: (0..128).map(|n| std::array::from_fn(|k| ((n as f64 + 0.5) * (k as f64 + 0.5) * std::f64::consts::PI / 128.0).cos() as f32 / 8.0)).collect(),
    }
});

fn descifrado(clave: u64) -> [u8; 256] {
    let k: [u8; 7] = std::array::from_fn(|i| (clave.wrapping_sub(1) >> (8 * i)) as u8);
    let semillas = [
        k[1], k[1] ^ k[6], k[2] ^ k[3], k[2], k[2] ^ k[1], k[3] ^ k[4], k[3], k[3] ^ k[2],
        k[4] ^ k[5], k[4], k[4] ^ k[3], k[5] ^ k[6], k[5], k[5] ^ k[4], k[6] ^ k[1], k[6],
    ];
    let mezcla = |x: u8| -> [u8; 16] {
        let (m, a, mut x) = ((x & 1) << 3 | 5, x & 14 | 1, x >> 4);
        std::array::from_fn(|_| {
            x = x.wrapping_mul(m).wrapping_add(a) & 15;
            x
        })
    };
    let altos = mezcla(k[0]);
    let base: Vec<u8> = (0..16).flat_map(|i| mezcla(semillas[i]).map(|b| altos[i] << 4 | b)).collect();
    let mut t = [0; 256];
    t[255] = 255;
    let orden = (1..=256).map(|i| base[(17 * i) & 255]).filter(|b| !matches!(b, 0 | 255));
    t[1..255].iter_mut().zip(orden).for_each(|(a, b)| *a = b);
    t
}

/// Lee bits de una trama; más allá del final, ceros.
struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn leer(&mut self, n: usize) -> i32 {
        let b = |i: usize| *self.d.get((self.pos >> 3) + i).unwrap_or(&0) as u32;
        let v = (b(0) << 16 | b(1) << 8 | b(2)) << 8 << (self.pos & 7);
        self.pos += n;
        if n == 0 { 0 } else { (v >> (32 - n)) as i32 }
    }
}

struct Cancion {
    datos: Vec<u8>, // ya descifrados, solo las tramas
    version: u16,
    hz: u32,
    tramas: usize,
    tam: usize,
    retraso: usize,
    /// Muestras por canal, sin el relleno de los extremos.
    largo: usize,
    res: (i32, i32),
    bandas: usize,
    base: usize,
    estereo: usize,
}

/// Lo que cada trama le deja a la siguiente.
type Cola = [[f32; 128]; 2];

impl Cancion {
    fn leer(ruta: &Path, solo_cabecera: bool) -> Result<Self> {
        let awb = if solo_cabecera {
            let mut b = vec![];
            std::io::Read::read_to_end(&mut std::io::Read::take(std::fs::File::open(ruta)?, 8192), &mut b)?;
            b
        } else {
            std::fs::read(ruta)?
        };
        Self::de(&awb, solo_cabecera).with_context(|| format!("No sé leer {}", ruta.display()))
    }

    fn de(awb: &[u8], solo_cabecera: bool) -> Result<Self> {
        let trozo = |d: &[u8], i: usize, n: usize| d.get(i..i + n).map(<[u8]>::to_vec).context("archivo incompleto");
        let chico = |i: usize, n: usize| anyhow::Ok(trozo(awb, i, n)?.iter().rev().fold(0usize, |a, &b| a << 8 | b as usize));
        ensure!(awb.starts_with(b"AFS2"), "no es un .awb");
        let (ancho, ancho_id, n, alineado, subclave) = (chico(5, 1)?, chico(6, 2)?, chico(8, 4)?, chico(12, 2)?, chico(14, 2)? as u64);
        let i = 16 + ancho_id * n;
        let (inicio, fin) = (chico(i, ancho)?, chico(i + ancho, ancho)?);
        let inicio = inicio.next_multiple_of(alineado.max(1));
        let d = awb.get(inicio..if solo_cabecera { awb.len().min(fin) } else { fin }).context("archivo incompleto")?;

        let be = |d: &[u8]| d.iter().fold(0usize, |a, &b| a << 8 | b as usize);
        let (version, cabecera) = (be(&trozo(d, 4, 2)?) as u16, be(&trozo(d, 6, 2)?));
        let limpia: Vec<u8> = trozo(d, 0, cabecera)?.iter().map(|b| b & 0x7F).collect();
        let donde = |que: &[u8; 4]| limpia.windows(4).position(|w| w == que).context("cabecera rara");
        let fmt = trozo(d, donde(b"fmt\0")? + 4, 12)?;
        let comp = trozo(d, donde(b"comp")? + 4, 11)?;
        let (hz, tramas, retraso, relleno) = (be(&fmt[1..4]) as u32, be(&fmt[4..8]), be(&fmt[8..10]), be(&fmt[10..12]));
        let tam = be(&comp[..2]);
        let [res_min, res_max, pistas, _, bandas, base, estereo, por_grupo, ms] = comp[2..11].try_into().unwrap();
        if !matches!(version, 0x200 | 0x300) || fmt[0] != 2 || pistas != 1 || por_grupo != 0 || ms != 0 || hz == 0 || bandas > 128 || base as usize + estereo as usize > 128 || res_max > 15 {
            bail!("HCA de un tipo no previsto: {version:x} {comp:x?}");
        }
        let largo = (tramas * TRAMA).checked_sub(retraso + relleno).context("cabecera rara")?;
        let mut datos = if solo_cabecera { vec![] } else { trozo(d, cabecera, tam * tramas)? };
        if limpia.get(donde(b"ciph")? + 5) == Some(&56) {
            let clave = if subclave == 0 { CLAVE } else { CLAVE.wrapping_mul(subclave << 16 | ((!subclave & 0xFFFF) + 2)) };
            let t = descifrado(clave);
            datos.iter_mut().for_each(|b| *b = t[*b as usize]);
        }
        Ok(Self { datos, version, hz, tramas, tam, retraso, largo, res: (res_min as i32, res_max as i32), bandas: bandas as usize, base: base as usize, estereo: estereo as usize })
    }

    /// Descodifica la trama `t` en `salida` (izquierda y derecha alternadas).
    fn trama(&self, t: usize, cola: &mut Cola, salida: &mut [f32]) -> Result<()> {
        let tb = &*TABLAS;
        let mut b = Bits { d: &self.datos[t * self.tam..(t + 1) * self.tam], pos: 16 };
        ensure!(b.d.starts_with(&[255, 255]), "clave equivocada");
        let ruido = (b.leer(9) << 8) - b.leer(7);
        let leidas = [self.base + self.estereo, if self.estereo > 0 { self.base } else { self.bandas }];
        let (mut factores, mut resol) = ([[0i32; 128]; 2], [[0usize; 128]; 2]);
        let mut reparto = [7i32; 8];
        for c in 0..2 {
            let nb = b.leer(3) as usize;
            let tope = (1 << nb) - 1;
            let mut v = if nb > 0 { b.leer(6) } else { 0 };
            factores[c][0] = v;
            for f in &mut factores[c][1..leidas[c]] {
                if nb >= 6 {
                    v = b.leer(6);
                } else if nb > 0 {
                    let x = b.leer(nb);
                    v = if x == tope { b.leer(6) } else { v + x - (tope >> 1) };
                }
                ensure!((0..64).contains(&v), "trama estropeada (factores)");
                *f = v;
            }
            if c == 1 && self.estereo > 0 {
                let mut v = b.leer(4);
                let hay = v < 15;
                if self.version == 0x200 {
                    reparto[0] = v;
                    reparto[1..].iter_mut().for_each(|r| *r = if hay { b.leer(4) } else { 0 });
                } else if hay {
                    let nb = b.leer(2) as usize;
                    let tope = (2 << nb) - 1;
                    reparto[0] = v;
                    for r in &mut reparto[1..] {
                        if nb == 3 {
                            v = b.leer(4);
                        } else {
                            let x = b.leer(nb + 1);
                            v = if x == tope { b.leer(4) } else { v + x - (tope >> 1) };
                        }
                        ensure!((0..16).contains(&v), "trama estropeada (reparto)");
                        *r = v;
                    }
                }
            }
            for i in 0..leidas[c] {
                let f = factores[c][i];
                if f > 0 {
                    let curva = ((ruido + i as i32) >> 8) + 1 - ((5 * f) >> 1);
                    let r = if curva < 0 { 15 } else { tb.resolucion.get(curva as usize).map_or(0, |&r| r as i32) };
                    resol[c][i] = r.clamp(self.res.0, self.res.1) as usize;
                }
            }
        }

        let mut espectro = [[[0f32; 128]; 8]; 2];
        for s in 0..8 {
            for c in 0..2 {
                for i in 0..leidas[c] {
                    let r = resol[c][i];
                    if r == 0 {
                        continue;
                    }
                    let antes = b.pos;
                    let x = b.leer(BITS[r]);
                    let q = if r < 8 {
                        let (largo, valor) = tb.codigos[r][x as usize];
                        b.pos = antes + largo as usize;
                        valor as i32
                    } else {
                        if x >> 1 == 0 {
                            b.pos -= 1;
                        }
                        if x & 1 == 1 { -(x >> 1) } else { x >> 1 }
                    };
                    espectro[c][s][i] = tb.escala[factores[c][i] as usize] * tb.paso[r] * q as f32;
                }
            }
        }
        ensure!(b.pos <= self.tam * 8 - 16, "trama estropeada (se pasa de largo)");

        // Las bandas sin sitio para sus coeficientes se rellenan con otros de la misma trama, a su volumen.
        if self.res.0 == 0 {
            let mut azar = (t as u32).wrapping_mul(0x9E37_79B9) | 1;
            for c in 0..2 {
                let validas: Vec<usize> = (0..128).filter(|&i| resol[c][i] > 0).collect();
                if validas.is_empty() {
                    continue;
                }
                for i in (0..128).filter(|&i| resol[c][i] == 0 && factores[c][i] > 0) {
                    for e in &mut espectro[c] {
                        azar ^= azar << 13;
                        azar ^= azar >> 17;
                        azar ^= azar << 5;
                        let de = validas[(azar as usize >> 8) % validas.len()];
                        let k = factores[c][i] - factores[c][de] + 62;
                        if k > 0 {
                            e[i] = 2f32.powf(53.0 / 128.0 * (k - 62) as f32) * e[de];
                        }
                    }
                }
            }
        }
        if self.estereo > 0 {
            let [izq, der] = &mut espectro;
            for s in 0..8 {
                let k = (14 - reparto[s]).max(0) as f32 / 7.0;
                for i in self.base..self.bandas {
                    (izq[s][i], der[s][i]) = (izq[s][i] * k, izq[s][i] * (2.0 - k));
                }
            }
        }

        for c in 0..2 {
            for s in 0..8 {
                let mut x = [0f32; 128];
                for (e, fila) in espectro[c][s].iter().zip(&tb.dct).filter(|(e, _)| **e != 0.0) {
                    x.iter_mut().zip(fila).for_each(|(a, b)| *a += e * b);
                }
                for i in 0..64 {
                    let v = &tb.ventana;
                    let sale = [-x[64 + i] * v[i] + cola[c][i], x[127 - i] * v[64 + i] + cola[c][64 + i]];
                    salida[(s * 128 + i) * 2 + c] = sale[0];
                    salida[(s * 128 + 64 + i) * 2 + c] = sale[1];
                    cola[c][i] = x[63 - i] * v[127 - i];
                    cola[c][64 + i] = x[i] * v[63 - i];
                }
            }
        }
        Ok(())
    }

    /// Cuánto hay que subirla: en el juego van muy bajas. Mide el volumen como los servicios de música
    /// (EBU R128) y la deja a -14 LUFS, sin pasarse de pico.
    fn ganancia(&self) -> Result<f32> {
        // Los dos filtros que imitan el oído, para cualquier frecuencia de muestreo.
        let filtro = |f: f32, q: f32, alto: Option<f32>| -> [f64; 5] {
            let k = (PI * f / self.hz as f32).tan() as f64;
            let q = q as f64;
            let a0 = 1.0 + k / q + k * k;
            let (a1, a2) = (2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0);
            match alto {
                Some(db) => {
                    let vh = 10f64.powf(db as f64 / 20.0);
                    let vb = vh.powf(0.499_666_774_154_541_6);
                    [(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0, a1, a2]
                }
                None => [1.0, -2.0, 1.0, a1, a2],
            }
        };
        let filtros = [filtro(1_681.974_5, 0.707_175_2, Some(3.999_843_9)), filtro(38.135_47, 0.500_327_05, None)];
        let mut estado = [[[0f64; 2]; 2]; 2];
        let decima = self.hz as usize / 10;
        let (mut sumas, mut suma, mut llevo) = (vec![], 0f64, 0);
        let (mut cola, mut m, mut pico) = ([[0.0; 128]; 2], vec![0f32; TRAMA * 2], 0f32);
        for t in 0..self.tramas {
            self.trama(t, &mut cola, &mut m)?;
            for par in m.chunks_exact(2) {
                for c in 0..2 {
                    pico = pico.max(par[c].abs());
                    let mut x = par[c] as f64;
                    for (f, e) in filtros.iter().zip(&mut estado[c]) {
                        let y = f[0] * x + e[0];
                        *e = [f[1] * x - f[3] * y + e[1], f[2] * x - f[4] * y];
                        x = y;
                    }
                    suma += x * x;
                }
                llevo += 1;
                if llevo == decima {
                    sumas.push(std::mem::take(&mut suma) / decima as f64);
                    llevo = 0;
                }
            }
        }
        let bloques: Vec<f64> = sumas.windows(4).map(|v| v.iter().sum::<f64>() / 4.0).collect();
        let lufs = |e: f64| -0.691 + 10.0 * e.log10();
        let media = |mas_de: f64| {
            let (n, s) = bloques.iter().filter(|e| lufs(**e) > mas_de).fold((0, 0.0), |(n, s), e| (n + 1, s + e));
            (n > 0).then(|| lufs(s / n as f64))
        };
        let Some(volumen) = media(-70.0).and_then(|v| media(v - 10.0)) else { return Ok(1.0) };
        let db = (-14.0 - volumen).min(-1.5 - 20.0 * pico.log10() as f64);
        Ok(10f64.powf(db / 20.0) as f32)
    }
}

/// Lo que dura, sin leer más que el principio.
pub fn duracion(ruta: &Path) -> Result<f32> {
    let c = Cancion::leer(ruta, true)?;
    Ok(c.largo as f32 / c.hz as f32)
}

/// Una canción lista para sonar.
pub struct Musica {
    c: Arc<Cancion>,
    ganancia: f32,
    cola: Cola,
    trama: Vec<f32>,
    /// La siguiente que toca descodificar.
    cual: usize,
    /// Por dónde va, contando los dos canales y desde la primera trama.
    pos: usize,
}

impl Musica {
    /// Tarda un poco, porque mide el volumen de la canción entera: mejor en otro hilo.
    pub fn abrir(ruta: &Path) -> Result<Self> {
        let c = Cancion::leer(ruta, false)?;
        let ganancia = c.ganancia()?;
        let pos = c.retraso * 2;
        let mut m = Self { c: Arc::new(c), ganancia, cola: [[0.0; 128]; 2], trama: vec![0.0; TRAMA * 2], cual: 0, pos };
        m.ir(pos);
        Ok(m)
    }

    fn ir(&mut self, pos: usize) {
        // Desde la trama de antes: cada una necesita la cola de la anterior.
        self.pos = pos;
        self.cual = (pos / (TRAMA * 2)).saturating_sub(1);
        self.cola = [[0.0; 128]; 2];
        while self.cual <= pos / (TRAMA * 2) && self.cual < self.c.tramas {
            self.siguiente();
        }
    }

    fn siguiente(&mut self) {
        if self.c.trama(self.cual, &mut self.cola, &mut self.trama).is_err() {
            self.trama.fill(0.0);
        }
        self.cual += 1;
    }
}

impl Iterator for Musica {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.pos >= (self.c.retraso + self.c.largo) * 2 {
            return None;
        }
        if self.pos / (TRAMA * 2) >= self.cual {
            self.siguiente();
        }
        let x = self.trama[self.pos % (TRAMA * 2)];
        self.pos += 1;
        Some(x * self.ganancia)
    }
}

impl Source for Musica {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        ChannelCount::new(2).unwrap()
    }

    fn sample_rate(&self) -> SampleRate {
        SampleRate::new(self.c.hz).unwrap()
    }

    fn total_duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f64(self.c.largo as f64 / self.c.hz as f64))
    }

    fn try_seek(&mut self, a: Duration) -> Result<(), SeekError> {
        let n = ((a.as_secs_f64() * self.c.hz as f64) as usize).min(self.c.largo);
        self.ir((self.c.retraso + n) * 2 + self.pos % 2);
        Ok(())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Contra lo que sacaba el extractor (`modelos/musica`), con la lista «id<tab>archivo» de la variable LISTA.
    #[test]
    #[ignore = "necesita el juego y modelos/musica"]
    fn suena_igual_que_antes() {
        let lista = std::fs::read_to_string(std::env::var("LISTA").unwrap()).unwrap();
        let lista: Vec<_> = lista.lines().filter_map(|l| l.split_once('\t')).collect();
        std::thread::scope(|h| {
            for parte in lista.chunks(lista.len().div_ceil(6)) {
                h.spawn(move || {
                    for (id, ruta) in parte {
                        let t = std::time::Instant::now();
                        let mut m = Musica::abrir(Path::new(ruta)).unwrap();
                        let tardado = t.elapsed();
                        let ogg = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("modelos/musica/{id}.ogg"));
                        let d = rodio::Decoder::try_from(std::fs::File::open(ogg).unwrap()).unwrap();
                        assert_eq!(d.sample_rate(), m.sample_rate());
                        let (ganancia, mitad) = (m.ganancia, m.total_duration().unwrap() / 2);
                        let (mut error, mut total, mut n) = (0f64, 0f64, 0usize);
                        let mia: Vec<f32> = m.by_ref().collect();
                        if let Ok(d) = std::env::var("CRUDO") {
                            let sin: Vec<u8> = mia.iter().flat_map(|x| (x / ganancia).to_le_bytes()).collect();
                            std::fs::write(Path::new(&d).join(format!("{id}.f32")), sin).unwrap();
                        }
                        for (a, b) in mia.iter().zip(d) {
                            error += ((a - b) as f64).powi(2);
                            total += (b as f64).powi(2);
                            n += 1;
                        }
                        let db = 10.0 * (error / total).log10();
                        m.try_seek(mitad).unwrap();
                        let i = (mitad.as_secs_f64() * m.c.hz as f64) as usize * 2;
                        let salto = m.take(9000).zip(&mia[i..]).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
                        println!("{id}: error {db:.1} dB, ganancia {ganancia:.3}, {} de {n} muestras, {tardado:.0?}, salto {salto}", mia.len());
                        assert!(db < -10.0 && salto < 1e-6 && mia.len().abs_diff(n) < 9000, "{id}");
                    }
                });
            }
        });
    }
}
