//! Lo que añade la persona: modelos suyos (.glb, .vrm) y archivos del juego modificados. Cada mod tiene su
//! carpeta en `datos/mods`, con una copia de los archivos y un `mod.json`.

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    hash::{DefaultHasher, Hash, Hasher},
    io::Read,
    path::{Path, PathBuf},
};

/// Los personajes de los mods se numeran a partir de aquí: los del juego no llegan ni de lejos.
pub const PRIMERO: u32 = 1_000_000;
/// Lo que se está dispuesto a descomprimir de un .zip.
const TOPE: u64 = 600 << 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Uso {
    #[default]
    Personaje,
    Traje,
    Sustituir,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Mod {
    pub nombre: String,
    pub activo: bool,
    pub uso: Uso,
    /// De quién es el traje, o a quién sustituye.
    pub uma: u32,
    pub escala: f32,
    /// El archivo de un modelo propio.
    pub modelo: Option<String>,
    /// Archivo → el del juego al que sustituye.
    pub piezas: BTreeMap<String, String>,
    #[serde(skip)]
    pub carpeta: PathBuf,
}

impl Default for Mod {
    fn default() -> Self {
        Self { nombre: String::new(), activo: true, uso: Uso::Personaje, uma: 0, escala: 1.0, modelo: None, piezas: BTreeMap::new(), carpeta: PathBuf::new() }
    }
}

/// El personaje de un archivo del juego y su traje: «…/bdy1017_00/…» es el 1017 con el 00.
pub fn de_quien(asset: &str) -> Option<(u32, String)> {
    let n = asset.rsplit('/').next()?;
    let n = n.trim_start_matches("pfb_").trim_start_matches("tex_").trim_start_matches("mtl_");
    let c = n.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let mut l = c.split('_');
    let (id, traje) = (l.next()?, l.next().unwrap_or("00"));
    (id.len() == 4).then_some(())?;
    Some((id.parse().ok()?, traje.into()))
}

impl Mod {
    fn clave(&self) -> String {
        self.carpeta.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    /// Cómo se llama su traje en la app.
    pub fn traje(&self) -> String {
        format!("mod:{}", self.clave())
    }

    /// El número de su personaje.
    pub fn id(&self) -> u32 {
        let mut h = DefaultHasher::new();
        self.clave().hash(&mut h);
        PRIMERO + (h.finish() % 1_000_000_000) as u32
    }

    pub fn ruta(&self) -> Option<PathBuf> {
        self.modelo.as_ref().map(|m| self.carpeta.join(m))
    }

    /// El cuerpo que trae, si lo trae: el único que puede ser un traje aparte. `true` si es de chibi.
    pub fn cuerpo(&self) -> Option<(bool, u32, String)> {
        self.piezas.values().find_map(|a| {
            let chibi = a.starts_with("3d/chara/mini/body/") && a.contains("/pfb_mbdy");
            (chibi || a.starts_with("3d/chara/body/") && a.contains("/pfb_bdy")).then(|| de_quien(a)).flatten().map(|(id, t)| (chibi, id, t))
        })
    }

    /// Los archivos con los que cambiar los del juego al sacar el personaje `id`: suyos, o de los que comparten todas.
    pub fn piezas_para(&self, id: u32) -> impl Iterator<Item = (String, PathBuf)> + '_ {
        self.piezas.iter().filter(move |(_, a)| de_quien(a).is_none_or(|(n, _)| n == id || n < 1000)).map(|(f, a)| (a.clone(), self.carpeta.join(f)))
    }

    pub fn guardar(&self) -> Result<()> {
        std::fs::create_dir_all(&self.carpeta)?;
        std::fs::write(self.carpeta.join("mod.json"), serde_json::to_vec_pretty(self)?).context("No he podido guardar el mod")
    }
}

pub fn leer(carpeta: &Path) -> Vec<Mod> {
    let mut l: Vec<Mod> = std::fs::read_dir(carpeta)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|d| {
            let m: Mod = serde_json::from_slice(&std::fs::read(d.path().join("mod.json")).ok()?).ok()?;
            Some(Mod { carpeta: d.path(), escala: m.escala.clamp(0.2, 3.0), ..m })
        })
        .collect();
    l.sort_by_key(|m| m.nombre.to_lowercase());
    l
}

fn es_modelo(nombre: &str, b: &[u8]) -> bool {
    b.starts_with(b"glTF") && [".glb", ".vrm"].iter().any(|e| nombre.to_lowercase().ends_with(e))
}

/// Copia lo que haya en `rutas` (archivos, carpetas o .zip). `identificar` dice a qué archivo del juego sustituye otro.
pub fn anadir(mods: &Path, rutas: Vec<PathBuf>, identificar: impl Fn(&Path) -> Result<String>) -> Result<Vec<Mod>> {
    let aparte = mods.join(format!(".nuevo{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&aparte);
    std::fs::create_dir_all(&aparte).context("No he podido guardar el mod")?;
    let r = anadir_desde(mods, &aparte, rutas, identificar);
    let _ = std::fs::remove_dir_all(&aparte);
    r
}

fn anadir_desde(mods: &Path, aparte: &Path, rutas: Vec<PathBuf>, identificar: impl Fn(&Path) -> Result<String>) -> Result<Vec<Mod>> {
    // De dónde sale cada archivo, y el nombre del mod si no lo da el propio archivo.
    let mut archivos: Vec<(PathBuf, String)> = vec![];
    let mut pendientes: Vec<(PathBuf, usize, Option<String>)> = rutas.into_iter().map(|r| (r, 0, None)).collect();
    while let Some((r, hondo, de)) = pendientes.pop() {
        let nombre = || r.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        if r.is_dir() {
            if hondo < 6 {
                let de = de.clone().or_else(|| Some(r.file_name().unwrap_or_default().to_string_lossy().into_owned()));
                pendientes.extend(std::fs::read_dir(&r)?.flatten().map(|e| (e.path(), hondo + 1, de.clone())));
            }
        } else if r.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            let fuera = aparte.join(archivos.len().to_string());
            descomprimir(&r, &fuera)?;
            archivos.extend(std::fs::read_dir(&fuera)?.flatten().map(|e| (e.path(), nombre())));
        } else {
            ensure!(!["rar", "7z"].iter().any(|x| r.extension().is_some_and(|e| e.eq_ignore_ascii_case(x))), "Descomprime antes ese archivo: solo sé abrir los .zip");
            let n = de.clone().unwrap_or_else(nombre);
            archivos.push((r, n));
        }
    }
    let mut nuevos: Vec<(Mod, Vec<PathBuf>)> = vec![];
    // Las piezas de un mismo personaje van juntas: cuerpo, cabeza, texturas…
    let mut por_uma: HashMap<(String, u32), usize> = HashMap::new();
    let mut por_que = None;
    for (r, de) in archivos {
        let nombre = r.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut cabeza = [0; 8];
        let leidos = std::fs::File::open(&r).and_then(|mut f| f.read(&mut cabeza)).unwrap_or(0);
        if es_modelo(&nombre, &cabeza[..leidos]) {
            let titulo = r.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            nuevos.push((Mod { nombre: titulo, modelo: Some(nombre), ..Default::default() }, vec![r]));
        } else if cabeza.starts_with(b"UnityFS") {
            match identificar(&r) {
                Ok(asset) => {
                    let uma = de_quien(&asset).map_or(0, |x| x.0);
                    let i = *por_uma.entry((if uma < 1000 { String::new() } else { de.clone() }, uma)).or_insert(nuevos.len());
                    if i == nuevos.len() {
                        nuevos.push((Mod { nombre: de, uma, uso: Uso::Sustituir, ..Default::default() }, vec![]));
                    }
                    let (m, l) = &mut nuevos[i];
                    m.piezas.insert(nombre, asset);
                    if m.cuerpo().is_some() {
                        m.uso = Uso::Traje;
                    }
                    l.push(r);
                }
                Err(e) => por_que = Some(e),
            }
        }
    }
    if nuevos.is_empty() {
        return Err(por_que.unwrap_or_else(|| anyhow::anyhow!("Ahí no hay ningún modelo que conozca (.glb, .vrm o archivos del juego)")));
    }
    let mut r = vec![];
    for (mut m, l) in nuevos {
        let limpio: String = m.nombre.chars().map(|c| if c.is_alphanumeric() || "-_ ".contains(c) { c } else { '_' }).take(40).collect();
        let limpio = if limpio.trim().is_empty() { "mod" } else { limpio.trim() };
        m.carpeta = (1..).map(|n| mods.join(if n == 1 { limpio.to_owned() } else { format!("{limpio} {n}") })).find(|d| !d.exists()).unwrap();
        std::fs::create_dir_all(&m.carpeta)?;
        for a in l {
            std::fs::copy(&a, m.carpeta.join(a.file_name().unwrap_or_default())).context("No he podido guardar el mod")?;
        }
        m.guardar()?;
        r.push(m);
    }
    Ok(r)
}

/// Solo los archivos, sin sus carpetas: así un .zip con rutas raras no puede escribir fuera.
fn descomprimir(zip: &Path, en: &Path) -> Result<()> {
    std::fs::create_dir_all(en)?;
    let mut z = zip::ZipArchive::new(std::fs::File::open(zip)?).context("No he podido abrir ese .zip")?;
    let mut queda = TOPE;
    for i in 0..z.len() {
        let e = z.by_index(i).context("No he podido abrir ese .zip")?;
        let nombre = e.name().rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
        if e.is_dir() || nombre.is_empty() || nombre.contains(':') || nombre.starts_with("..") {
            continue;
        }
        let mut b = vec![];
        e.take(queda + 1).read_to_end(&mut b).context("No he podido abrir ese .zip")?;
        if b.len() as u64 > queda {
            bail!("Ese .zip es demasiado grande");
        }
        queda -= b.len() as u64;
        if es_modelo(&nombre, &b) || b.starts_with(b"UnityFS") {
            std::fs::write(en.join(nombre), b)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::io::Write;

    #[test]
    fn de_quien_es() {
        assert_eq!(de_quien("3d/chara/body/bdy1017_00/pfb_bdy1017_00"), Some((1017, "00".into())));
        assert_eq!(de_quien("3d/chara/mini/head/mchr1001_30/pfb_mchr1001_30_hair"), Some((1001, "30".into())));
        assert_eq!(de_quien("3d/chara/mini/body/mbdy0002_00/pfb_mbdy0002_00_00_0"), Some((2, "00".into())));
        assert_eq!(de_quien("shader"), None);
    }

    #[test]
    fn se_anade_de_un_zip() {
        let d = std::env::temp_dir().join(format!("mods{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let z = d.join("Traje bonito.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&z).unwrap());
        for (n, b) in [("a/pfb_bdy1017_00", &b"UnityFS\0x"[..]), ("a/pfb_chr1017_00", b"UnityFS\0y"), ("../../fuera.glb", b"glTFxxxx"), ("LEEME.txt", b"hola")] {
            w.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(b).unwrap();
        }
        w.finish().unwrap();
        let m = anadir(&d.join("mods"), vec![z], |r| {
            let n = r.file_name().unwrap().to_str().unwrap().to_owned();
            Ok(format!("3d/chara/{}/{}/{n}", if n.contains("bdy") { "body" } else { "head" }, &n[4..]))
        })
        .unwrap();
        assert_eq!(m.len(), 2);
        let l = leer(&d.join("mods"));
        let t = l.iter().find(|m| m.uso == Uso::Traje).unwrap();
        assert_eq!((t.nombre.as_str(), t.uma, t.piezas.len(), t.cuerpo()), ("Traje bonito", 1017, 2, Some((false, 1017, "00".into()))));
        assert_eq!((t.piezas_para(1017).count(), t.piezas_para(1001).count()), (2, 0));
        let p = l.iter().find(|m| m.uso == Uso::Personaje).unwrap();
        assert!(p.ruta().unwrap().starts_with(d.join("mods")) && p.ruta().unwrap().exists() && p.id() >= PRIMERO);
        std::fs::remove_dir_all(d).unwrap();
    }
}
