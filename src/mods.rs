//! Lo que añade la persona: modelos suyos (.glb, .vrm) y archivos del juego modificados. Cada mod tiene su
//! carpeta en `datos/mods`, con una copia de los archivos y un `mod.json`.

use crate::comprimidos::{self, TOPE, cabeza};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

/// Los personajes de los mods se numeran a partir de aquí: los del juego no llegan ni de lejos.
pub const PRIMERO: u32 = 1_000_000;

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
        self.cuerpos().next()
    }

    fn cuerpos(&self) -> impl Iterator<Item = (bool, u32, String)> + '_ {
        self.piezas.values().filter_map(|a| {
            let chibi = a.starts_with("3d/chara/mini/body/") && a.contains("/pfb_mbdy");
            let es = (chibi || a.starts_with("3d/chara/body/") && a.contains("/pfb_bdy")) && !a.contains("/clothes/");
            let (id, t) = de_quien(a).filter(|x| es && x.0 >= 1000)?;
            Some((chibi, id, t))
        })
    }

    /// Los trajes que cambia de un personaje: para verlo tiene que llevar uno de ellos.
    pub fn trajes_de(&self, id: u32) -> Vec<String> {
        let de_cuerpo = |a: &&String| ["bdy", "mbdy"].iter().any(|x| ultimo(a).split_once('_').is_some_and(|n| n.1.starts_with(x)));
        self.piezas.values().filter(de_cuerpo).filter_map(|a| de_quien(a)).filter(|x| x.0 == id).map(|x| x.1).collect()
    }

    /// Cuántos personajes cambia, sin contar lo que comparten todos.
    pub fn cuantos(&self) -> usize {
        self.piezas.values().filter_map(|a| de_quien(a)).map(|x| x.0).filter(|n| *n >= 1000).collect::<std::collections::BTreeSet<_>>().len()
    }

    /// Alguno de los que cambia, para verlo.
    pub fn alguno(&self) -> Option<u32> {
        self.piezas.values().filter_map(|a| de_quien(a)).map(|x| x.0).find(|n| *n >= 1000)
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

/// Un archivo de los que se añaden: dónde está y cuál era su ruta dentro de lo que se ha añadido.
struct Suelto {
    en: PathBuf,
    ruta: String,
}

/// Lo que se dice de un archivo del juego para saber cuál es: dónde está y su ruta dentro del mod.
pub type Pieza = (PathBuf, String);

/// Las carpetas que traen copias de los originales o capturas.
const SOBRAN: [&str; 4] = ["backup", "preview", "previews", "__macosx"];
/// Donde los cargadores de mods apuntan cómo se llama cada uno.
const FICHAS: [&str; 7] = ["umml-mod.json", "setting.json", "settings.json", "setting.yml", "setting.yaml", "meta.json", "modinfo.json"];
/// A partir de cuántos personajes un mod es una colección, que va entera en uno.
const COLECCION: usize = 4;
/// Para no recorrer un disco entero si se suelta la carpeta que no es.
const MUCHOS: usize = 30_000;

fn ultimo(ruta: &str) -> &str {
    ruta.rsplit('/').next().unwrap_or(ruta)
}

fn sin_extension(nombre: &str) -> &str {
    nombre.rsplit_once('.').map_or(nombre, |x| x.0)
}

fn es_modelo(nombre: &str, b: &[u8]) -> bool {
    b.starts_with(b"glTF") && [".glb", ".vrm"].iter().any(|e| nombre.to_lowercase().ends_with(e))
}

/// Una textura de un personaje guardada como imagen: «tex_bdy1017_00_diff.png». Van dentro de otros archivos
/// del juego, así que se cambian por su nombre.
pub fn es_imagen(f: &Path) -> bool {
    imagen(&f.file_name().unwrap_or_default().to_string_lossy()).is_some()
}

fn imagen(nombre: &str) -> Option<String> {
    let n = nombre.to_lowercase();
    let n = n.strip_suffix(".png")?;
    let de = n.strip_prefix("tex_")?;
    (["bdy", "chr", "mbdy", "mchr", "tail", "mtail"].iter().any(|x| de.strip_prefix(x).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))))
        .then(|| format!("{IMAGEN}{n}"))
}

/// Delante del nombre de una textura que se cambia por una imagen.
const IMAGEN: &str = "imagen/";

/// Si es de los que se usan: de los personajes, y no lo que llevan en la mano ni las texturas de cuando llueve.
fn sirve(asset: &str) -> bool {
    let Some(i) = asset.find("3d/chara/") else { return asset.starts_with(IMAGEN) };
    let de = asset[i + 9..].split('/').next().unwrap_or_default();
    !["prop", "toonprop", "richprop", "sweat"].contains(&de) && !asset.ends_with("_wet") && !asset.ends_with("dirt")
}

/// Si una carpeta parece de un mod, para distinguirla de una de canciones.
pub fn es_carpeta_de_mod(d: &Path) -> bool {
    let nombre = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let suyo = |n: &str| ["assets", "3d", "sourceresources", "edittexture"].contains(&n) || FICHAS.contains(&n);
    let dentro = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().take(200).map(|e| e.path()).collect::<Vec<_>>();
    let vale = |p: &Path| suyo(&nombre(p)) || p.is_file() && { let c = cabeza(p); c.starts_with(b"UnityFS") || es_modelo(&nombre(p), &c) };
    let l = dentro(d);
    suyo(&nombre(d)) || l.iter().any(|p| vale(p)) || l.iter().filter(|p| p.is_dir()).take(20).any(|p| dentro(p).iter().any(|p| vale(p)))
}

/// Copia lo que haya en `rutas` (archivos, carpetas, .zip, .7z o .rar). `identificar` dice a qué archivos del juego
/// sustituyen otros.
pub fn anadir(mods: &Path, rutas: Vec<PathBuf>, identificar: impl Fn(&[Pieza]) -> Result<Vec<Option<String>>>) -> Result<Vec<Mod>> {
    static VEZ: AtomicU32 = AtomicU32::new(0);
    let aparte = mods.join(format!(".nuevo{}-{}", std::process::id(), VEZ.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&aparte);
    std::fs::create_dir_all(&aparte).context("No he podido guardar el mod")?;
    let r = juntar(&aparte, rutas).and_then(|l| anadir_desde(mods, &aparte, l, identificar));
    let _ = std::fs::remove_dir_all(&aparte);
    r
}

/// Todos los archivos que hay, también los de los comprimidos que haya dentro de otros.
fn juntar(aparte: &Path, rutas: Vec<PathBuf>) -> Result<Vec<Suelto>> {
    let nombre = |r: &Path| r.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut pendientes: Vec<(PathBuf, String, usize)> = rutas
        .into_iter()
        .map(|r| {
            let n = nombre(&r);
            // «assets» no dice de quién es: el nombre del mod es el de la carpeta que la tiene.
            let n = match r.parent().map(nombre) {
                Some(p) if r.is_dir() && !p.is_empty() && ["assets", "3d", "sourceresources"].contains(&n.to_lowercase().as_str()) => format!("{p}/{n}"),
                _ => n,
            };
            (r, n, 0)
        })
        .collect();
    let sobra = |ruta: &str| ruta.split('/').any(|c| SOBRAN.contains(&c.to_lowercase().as_str()));
    let (mut l, mut queda, mut sacados, mut fallo) = (vec![], TOPE, 0, None);
    while let Some((r, ruta, hondo)) = pendientes.pop() {
        if r.is_dir() {
            if hondo < 16 && (hondo == 0 || !sobra(&ruta)) {
                pendientes.extend(std::fs::read_dir(&r)?.flatten().map(|e| (e.path(), format!("{ruta}/{}", e.file_name().to_string_lossy()), hondo + 1)));
            }
        } else if let Some(f) = comprimidos::formato(&cabeza(&r)) {
            // Uno dentro de otro, y de otro… no es un mod.
            if comprimidos::es_otra_parte(ultimo(&ruta)) || hondo > 32 {
                continue;
            }
            sacados += 1;
            match comprimidos::sacar(&r, f, &aparte.join(sacados.to_string()), &mut queda, |x| !sobra(&x.replace('\\', "/"))) {
                Ok(d) => pendientes.extend(d.into_iter().map(|(r, x)| {
                    // Algunos ponen «./» delante de todo.
                    let x: Vec<&str> = x.split('/').filter(|c| !["", ".", ".."].contains(c)).collect();
                    (r, format!("{}/{}", sin_extension(&ruta), x.join("/")), hondo + 16)
                })),
                Err(e) if hondo == 0 => return Err(e),
                Err(e) => fallo = Some(e),
            }
        } else {
            l.push(Suelto { en: r, ruta });
        }
        ensure!(l.len() + pendientes.len() < MUCHOS, "Ahí hay demasiados archivos: añade solo la carpeta del mod");
    }
    // Con lo demás aún puede haber algún mod.
    if let Some(e) = fallo && l.is_empty() {
        return Err(e);
    }
    l.sort_by(|a, b| a.ruta.cmp(&b.ruta));
    Ok(l)
}

/// Lo que cuenta de un mod la ficha que lleva: cómo se llama y qué se puede elegir en él.
#[derive(Default)]
struct Ficha {
    nombre: Option<String>,
    /// Los archivos de cada opción que no va puesta de fábrica, y cómo se llama.
    aparte: Vec<(String, Vec<String>)>,
    /// Los de las que sí.
    puestas: Vec<String>,
}

impl Ficha {
    fn leer(ruta: &Path) -> Self {
        let b = if ruta.metadata().is_ok_and(|m| m.len() < 4 << 20) { std::fs::read(ruta).unwrap_or_default() } else { vec![] };
        let s = String::from_utf8_lossy(&b);
        let s = s.trim_start_matches('\u{feff}');
        let Ok(v) = serde_json::from_str::<serde_json::Value>(s) else {
            let titulo = s.lines().find_map(|l| l.strip_prefix("title:").or(l.strip_prefix("name:")));
            let nombre = titulo.map(|t| t.trim().trim_matches(['"', '\'']).to_owned()).filter(|t| !t.is_empty());
            return Self { nombre, ..Self::default() };
        };
        let texto = |v: &serde_json::Value, c: &str| v[c].as_str().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        let nombre = ["title", "name"].iter().find_map(|c| texto(&v, c).or_else(|| texto(&v["meta"], c)));
        let mut f = Self { nombre, ..Self::default() };
        let lista = |v: &serde_json::Value| v.as_array().cloned().unwrap_or_default();
        for g in lista(&v["option_groups"]) {
            let opciones = lista(&g["choices"]);
            // La de fábrica viene por su nombre, o en una lista si pueden ser varias.
            let mut de_fabrica: Vec<String> = match &g["default"] {
                serde_json::Value::Array(l) => l.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect(),
                d => d.as_str().map(str::to_owned).into_iter().collect(),
            };
            if de_fabrica.is_empty() && g["type"] != "multiple" {
                de_fabrica.extend(opciones.first().and_then(|o| texto(o, "name")));
            }
            for o in opciones {
                let archivos: Vec<String> = lista(&o["include"]).iter().filter_map(|x| x.as_str().map(|x| x.replace('\\', "/").to_lowercase())).collect();
                let n = texto(&o, "name").unwrap_or_default();
                if de_fabrica.contains(&n) {
                    f.puestas.extend(archivos);
                } else {
                    f.aparte.push((n, archivos));
                }
            }
        }
        f
    }

    /// En qué opción de las que no van puestas está ese archivo, si está en alguna.
    fn opcion(&self, ruta: &str) -> Option<&str> {
        let ruta = ruta.to_lowercase();
        let corta = ruta.strip_prefix("assets/").unwrap_or(&ruta);
        let en = |l: &[String]| l.iter().any(|p| casa(p, &ruta) || casa(p, corta));
        if en(&self.puestas) {
            return None;
        }
        self.aparte.iter().find(|(_, l)| en(l)).map(|(n, _)| n.as_str())
    }
}

/// Si una ruta es de las de un patrón: `*` es cualquier cosa sin salir de la carpeta, `**` también saliendo, y `?` una letra.
fn casa(patron: &str, ruta: &str) -> bool {
    fn va(p: &[u8], r: &[u8]) -> bool {
        match p {
            [] => r.is_empty(),
            [b'*', b'*', b'/', q @ ..] => va(q, r) || (0..r.len()).any(|i| r[i] == b'/' && va(q, &r[i + 1..])),
            [b'*', b'*', q @ ..] => (0..=r.len()).any(|i| va(q, &r[i..])),
            [b'*', q @ ..] => (0..=r.iter().position(|c| *c == b'/').unwrap_or(r.len())).any(|i| va(q, &r[i..])),
            [b'?', q @ ..] => r.first().is_some_and(|c| *c != b'/') && va(q, &r[1..]),
            [c, q @ ..] => r.first() == Some(c) && va(q, &r[1..]),
        }
    }
    patron.matches('*').count() < 8 && va(patron.as_bytes(), ruta.as_bytes())
}

/// Las piezas de un mod, según van apareciendo.
struct Grupo {
    /// De qué carpeta son.
    raiz: String,
    nombre: String,
    /// La opción o la variante, si no es la que va puesta.
    variante: Option<String>,
    uma: u32,
    /// Archivo → el del juego al que sustituye.
    piezas: Vec<(PathBuf, String, String)>,
}

fn anadir_desde(mods: &Path, aparte: &Path, archivos: Vec<Suelto>, identificar: impl Fn(&[Pieza]) -> Result<Vec<Option<String>>>) -> Result<Vec<Mod>> {
    let mut fichas: BTreeMap<String, Ficha> = BTreeMap::new();
    // La primera de la lista es la que más cuenta.
    for f in FICHAS {
        for a in &archivos {
            if let Some((d, n)) = a.ruta.rsplit_once('/') && n.eq_ignore_ascii_case(f) {
                fichas.entry(d.into()).or_insert_with(|| Ficha::leer(&a.en));
            }
        }
    }
    // La carpeta del mod: la que tiene la ficha, la que tiene «assets» o, si no, la de más afuera.
    let raiz = |ruta: &str| -> String {
        let mut d = ruta;
        while let Some((x, _)) = d.rsplit_once('/') {
            if fichas.contains_key(x) {
                return x.into();
            }
            d = x;
        }
        let partes: Vec<&str> = ruta.split('/').collect();
        match partes.iter().position(|c| c.eq_ignore_ascii_case("assets")) {
            Some(i) if i > 0 => partes[..i].join("/"),
            _ if partes.len() > 1 => partes[0].into(),
            _ => String::new(),
        }
    };
    let mut nuevos: Vec<(Mod, Vec<(PathBuf, String)>)> = vec![];
    let (mut del_juego, mut puestas) = (vec![], vec![]);
    for a in archivos {
        let (nombre, c) = (ultimo(&a.ruta).to_owned(), cabeza(&a.en));
        if es_modelo(&nombre, &c) {
            nuevos.push((Mod { nombre: sin_extension(&nombre).into(), modelo: Some(nombre.clone()), ..Default::default() }, vec![(a.en, nombre)]));
        } else if c.starts_with(b"UnityFS") {
            del_juego.push((a.en, a.ruta));
        } else if c.starts_with(b"\x89PNG") && let Some(i) = imagen(&nombre) {
            puestas.push((a, i));
        }
    }
    if !del_juego.is_empty() {
        let cuales = identificar(&del_juego)?;
        puestas.extend(del_juego.into_iter().zip(cuales).filter_map(|((en, ruta), c)| Some((Suelto { en, ruta }, c?))));
    }
    let mut grupos: Vec<Grupo> = vec![];
    for (a, asset) in puestas.into_iter().filter(|x| sirve(&x.1)) {
        let raiz = raiz(&a.ruta);
        let dentro = a.ruta.strip_prefix(raiz.as_str()).unwrap_or(&a.ruta).trim_start_matches('/');
        let ficha = fichas.get(&raiz);
        let mut variante = ficha.and_then(|f| f.opcion(dentro)).map(str::to_owned);
        // Lo que comparten todas va junto.
        let uma = de_quien(&asset).map_or(0, |x| if x.0 < 1000 { 0 } else { x.0 });
        let buscar = |v: &Option<String>, grupos: &[Grupo]| grupos.iter().position(|g| g.raiz == raiz && g.uma == uma && g.variante == *v);
        let mut i = buscar(&variante, &grupos);
        // Dos para lo mismo son dos versiones del mod, en dos carpetas.
        if i.is_some_and(|i| grupos[i].piezas.iter().any(|p| p.2 == asset)) {
            let d = dentro.rsplit_once('/').map_or(ultimo(&a.ruta), |x| x.0);
            let d = d.split('/').find(|c| !c.eq_ignore_ascii_case("assets")).unwrap_or(d);
            variante = Some(variante.map_or(d.to_owned(), |v| format!("{v}, {d}")));
            i = buscar(&variante, &grupos);
            if i.is_some_and(|i| grupos[i].piezas.iter().any(|p| p.2 == asset)) {
                continue;
            }
        }
        let i = i.unwrap_or_else(|| {
            let nombre = ficha.and_then(|f| f.nombre.clone()).unwrap_or_else(|| match ultimo(&raiz) {
                // Archivos sueltos: si se llaman con el código del juego, mejor lo que son.
                "" => {
                    let n = sin_extension(&a.ruta);
                    if n.len() == 32 && n.chars().all(|c| c.is_ascii_alphanumeric()) { ultimo(&asset).into() } else { n.into() }
                }
                n => n.into(),
            });
            grupos.push(Grupo { raiz: raiz.clone(), nombre, variante: variante.clone(), uma, piezas: vec![] });
            grupos.len() - 1
        });
        grupos[i].piezas.push((a.en, ultimo(&a.ruta).into(), asset));
    }
    // Las colecciones, en un solo mod: con cien trajes sueltos no habría quien se aclarase.
    let mut juntos: Vec<Grupo> = vec![];
    let cuantas = |g: &Grupo| grupos.iter().filter(|x| x.raiz == g.raiz && x.variante == g.variante).count();
    let coleccion: Vec<bool> = grupos.iter().map(|g| cuantas(g) > COLECCION).collect();
    for (g, c) in grupos.into_iter().zip(coleccion) {
        match juntos.iter_mut().find(|x| c && x.raiz == g.raiz && x.variante == g.variante) {
            Some(x) => x.piezas.extend(g.piezas),
            None => juntos.push(Grupo { uma: if c { 0 } else { g.uma }, ..g }),
        }
    }
    for mut g in juntos {
        // De los sueltos, el que mejor dice qué es: el cuerpo, o el modelo que haya.
        if g.raiz.is_empty() && let Some(p) = ["pfb_bdy", "pfb_mbdy", "pfb_"].iter().find_map(|x| g.piezas.iter().find(|p| ultimo(&p.2).starts_with(x))) {
            g.nombre = ultimo(&p.2).into();
        }
        let nombre = g.variante.as_ref().map_or(g.nombre.clone(), |v| format!("{} ({v})", g.nombre));
        // Las otras versiones, apagadas: puestas a la vez se pisarían.
        let mut m = Mod { nombre, uma: g.uma, uso: Uso::Sustituir, activo: g.variante.is_none(), ..Default::default() };
        let mut l = vec![];
        for (en, archivo, asset) in g.piezas {
            let archivo: String = archivo.chars().map(|c| if c.is_control() || r#"<>:"|?*\"#.contains(c) { '_' } else { c }).collect();
            let ya = |a: &str| a.eq_ignore_ascii_case("mod.json") || m.piezas.keys().any(|k| k.eq_ignore_ascii_case(a));
            let archivo = if ya(&archivo) { (2..).map(|n| format!("{n}_{archivo}")).find(|a| !ya(a)).unwrap() } else { archivo };
            m.piezas.insert(archivo.clone(), asset);
            l.push((en, archivo));
        }
        // Con varios cuerpos no sería un traje, sino varios.
        if m.uma > 0 && m.cuerpos().count() == 1 {
            m.uso = Uso::Traje;
        }
        nuevos.push((m, l));
    }
    ensure!(!nuevos.is_empty(), "Ahí no hay ningún modelo que conozca (.glb, .vrm o archivos del juego)");
    let mut r = vec![];
    for (mut m, l) in nuevos {
        let limpio: String = m.nombre.chars().map(|c| if c.is_alphanumeric() || "-_ ".contains(c) { c } else { '_' }).take(40).collect();
        let limpio = if limpio.trim().is_empty() { "mod" } else { limpio.trim() };
        m.carpeta = (1..).map(|n| mods.join(if n == 1 { limpio.to_owned() } else { format!("{limpio} {n}") })).find(|d| !d.exists()).unwrap();
        std::fs::create_dir_all(&m.carpeta)?;
        for (a, como) in l {
            let en = m.carpeta.join(como);
            // Lo descomprimido ya es una copia.
            if !(a.starts_with(aparte) && std::fs::rename(&a, &en).is_ok()) {
                std::fs::copy(&a, en).context("No he podido guardar el mod")?;
            }
        }
        m.guardar()?;
        r.push(m);
    }
    Ok(r)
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

    fn carpeta(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mods-{n}{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn zip(en: &Path, l: &[(&str, &[u8])]) {
        let mut w = zip::ZipWriter::new(std::fs::File::create(en).unwrap());
        for (n, b) in l {
            w.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(b).unwrap();
        }
        w.finish().unwrap();
    }

    /// Como lo haría el extractor, por el final de la ruta.
    fn conocer(l: &[Pieza]) -> Result<Vec<Option<String>>> {
        Ok(l.iter()
            .map(|(_, r)| {
                let n = ultimo(r);
                let d = n.split_once('_')?.1;
                Some(format!("3d/chara/{}/{d}/{n}", if n.contains("bdy") { "body" } else { "head" }))
            })
            .collect())
    }

    const U: &[u8] = b"UnityFS\0x";

    #[test]
    fn se_anade_de_un_zip() {
        let d = carpeta("zip");
        let z = d.join("Traje bonito.zip");
        zip(&z, &[("a/pfb_bdy1017_00", U), ("a/pfb_chr1017_00", U), ("../../fuera.glb", b"glTFxxxx"), ("LEEME.txt", b"hola")]);
        let m = anadir(&d.join("mods"), vec![z], conocer).unwrap();
        assert_eq!(m.len(), 2);
        let l = leer(&d.join("mods"));
        let t = l.iter().find(|m| m.uso == Uso::Traje).unwrap();
        assert_eq!((t.nombre.as_str(), t.uma, t.piezas.len(), t.cuerpo()), ("Traje bonito", 1017, 2, Some((false, 1017, "00".into()))));
        assert_eq!((t.piezas_para(1017).count(), t.piezas_para(1001).count()), (2, 0));
        let p = l.iter().find(|m| m.uso == Uso::Personaje).unwrap();
        assert!(p.ruta().unwrap().starts_with(d.join("mods")) && p.ruta().unwrap().exists() && p.id() >= PRIMERO);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn con_ficha_y_varios_dentro() {
        let d = carpeta("ficha");
        let dentro = d.join("dentro.zip");
        zip(&dentro, &[("setting.json", "\u{feff}{\"title\": \"El blanco\"}".as_bytes()), ("Assets/3d/pfb_bdy1068_10", U), ("Assets/tex_bdy1068_10_diff_wet", U)]);
        let z = d.join("todo.zip");
        let b = std::fs::read(&dentro).unwrap();
        zip(&z, &[("Negro/Assets/pfb_bdy1068_00", U), ("Negro/backup/pfb_bdy1068_00", U), ("blanco.zip", &b), ("Fotos/tex_bdy1001_00_diff.png", b"\x89PNG\r\n"), ("Fotos/foto.png", b"\x89PNG\r\n")]);
        let mut m = anadir(&d.join("mods"), vec![z], conocer).unwrap();
        m.sort_by(|a, b| a.nombre.cmp(&b.nombre));
        let v: Vec<_> = m.iter().map(|m| (m.nombre.as_str(), m.uma, m.uso, m.piezas.len())).collect();
        assert_eq!(v, [("El blanco", 1068, Uso::Traje, 1), ("Negro", 1068, Uso::Traje, 1), ("todo", 1001, Uso::Sustituir, 1)]);
        assert_eq!(m[2].piezas["tex_bdy1001_00_diff.png"], "imagen/tex_bdy1001_00_diff");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn colecciones_y_versiones() {
        let d = carpeta("colecciones");
        let m = d.join("Muchas");
        let pon = |r: String| {
            let r = m.join(r);
            std::fs::create_dir_all(r.parent().unwrap()).unwrap();
            std::fs::write(r, U).unwrap();
        };
        (0..6).for_each(|i| pon(format!("assets/x/pfb_bdy100{i}_00")));
        pon("assets/x/pfb_bdy0001_00".into());
        let r = anadir(&d.join("mods"), vec![m.clone()], conocer).unwrap();
        assert_eq!((r.len(), r[0].uso, r[0].uma, r[0].cuantos(), r[0].piezas.len()), (1, Uso::Sustituir, 0, 6, 7));
        assert_eq!(r[0].piezas_para(1003).count(), 2);
        // Dos versiones de lo mismo: la segunda, apagada.
        std::fs::remove_dir_all(&m).unwrap();
        pon("con lazo/pfb_bdy1001_00".into());
        pon("sin lazo/pfb_bdy1001_00".into());
        let r = anadir(&d.join("mods"), vec![m.clone()], conocer).unwrap();
        assert_eq!(r.iter().map(|m| (m.nombre.as_str(), m.activo)).collect::<Vec<_>>(), [("Muchas", true), ("Muchas (sin lazo)", false)]);
        // Las opciones de umml-mod.json.
        std::fs::remove_dir_all(&m).unwrap();
        pon("assets/base/pfb_chr1001_00".into());
        pon("assets/rojo/pfb_bdy1001_00".into());
        pon("assets/azul/pfb_bdy1001_00".into());
        let f = r#"{"title":"Lazos","option_groups":[{"name":"Color","type":"single","default":"Rojo","choices":[{"name":"Azul","include":["azul/**"]},{"name":"Rojo","include":["assets/rojo/*"]}]}]}"#;
        std::fs::write(m.join("umml-mod.json"), f).unwrap();
        let mut r = anadir(&d.join("mods"), vec![m], conocer).unwrap();
        r.sort_by_key(|m| !m.activo);
        assert_eq!(r.iter().map(|m| (m.nombre.as_str(), m.activo, m.piezas.len())).collect::<Vec<_>>(), [("Lazos", true, 2), ("Lazos (Azul)", false, 1)]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn patrones() {
        assert!(casa("a/**/b*", "a/x/y/bien") && casa("a/**", "a/x/y") && casa("**/c", "c") && casa("a?c", "abc"));
        assert!(!casa("a/*", "a/x/y") && !casa("a", "ab"));
    }
}
