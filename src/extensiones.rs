//! Las extensiones de Chrome que se le ponen al navegador interno. No se pueden instalar desde la tienda, que
//! solo funciona en Chrome y Edge: se copian de esos navegadores, que las guardan ya descomprimidas en este
//! mismo PC, o de un archivo .zip o .crx.

use crate::{cancion::Idioma, comprimidos::{self, Formato, cabeza}};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

/// Lo que puede ocupar una.
const TOPE: u64 = 300 << 20;
const NO: &str = "Ahí no hay ninguna extensión de Chrome";

#[derive(Clone, Debug, PartialEq)]
pub struct Extension {
    pub ruta: PathBuf,
    /// El de la tienda o, si viene de un archivo, uno sacado de su nombre. Es el de su carpeta.
    pub id: String,
    pub nombre: String,
    pub version: String,
    /// Su página de opciones, si tiene.
    pub opciones: Option<String>,
    /// De qué navegador es.
    pub de: &'static str,
}

fn json(a: &Path) -> Option<Value> {
    let t = std::fs::read_to_string(a).ok()?;
    serde_json::from_str(t.trim_start_matches('\u{feff}')).ok()
}

/// Los textos «__MSG_algo__» están aparte, uno por idioma.
fn traducido(d: &Path, m: &Value, s: &str, idioma: Idioma) -> Option<String> {
    let Some(clave) = s.strip_prefix("__MSG_").and_then(|s| s.strip_suffix("__")) else { return Some(s.into()) };
    let suyos: &[&str] = match idioma {
        Idioma::Espanol => &["es", "es_ES", "es_419"],
        Idioma::Ingles => &["en", "en_US", "en_GB"],
        Idioma::Japones => &["ja"],
    };
    suyos.iter().copied().chain(m["default_locale"].as_str()).filter(|l| !l.contains(['/', '\\', '.'])).find_map(|l| {
        let t = json(&d.join("_locales").join(l).join("messages.json"))?;
        t.as_object()?.iter().find(|x| x.0.eq_ignore_ascii_case(clave))?.1["message"].as_str().map(str::to_owned)
    })
}

/// La que hay en esa carpeta. Los temas y las aplicaciones de Chrome no sirven aquí.
fn leer(d: &Path, id: String, de: &'static str, idioma: Idioma) -> Option<Extension> {
    let m = json(&d.join("manifest.json"))?;
    if !m["manifest_version"].is_u64() || m.get("theme").is_some() || m.get("app").is_some() {
        return None;
    }
    let nombre = traducido(d, &m, m["name"].as_str()?, idioma).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| id.clone());
    let opciones = [&m["options_ui"]["page"], &m["options_page"], &m["action"]["default_popup"], &m["browser_action"]["default_popup"]]
        .iter()
        .find_map(|x| x.as_str().filter(|s| !s.is_empty()))
        .map(|s| s.trim_start_matches('/').to_owned());
    Some(Extension { ruta: d.into(), id, nombre, version: m["version"].as_str().unwrap_or_default().into(), opciones, de })
}

fn carpetas(d: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir())
}

fn ultimo(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn en_orden(mut l: Vec<Extension>) -> Vec<Extension> {
    l.sort_by_key(|e| e.nombre.to_lowercase());
    l
}

/// Las que ya tiene la caja.
pub fn puestas(en: &Path, idioma: Idioma) -> Vec<Extension> {
    en_orden(carpetas(en).filter(|d| !ultimo(d).starts_with('.')).filter_map(|d| leer(&d, ultimo(&d), "", idioma)).collect())
}

/// Las que la persona tiene en sus navegadores, con la versión más nueva de cada una.
pub fn de_los_navegadores(idioma: Idioma) -> Vec<Extension> {
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else { return vec![] };
    let mut l = vec![];
    for (de, d) in [("Chrome", "Google/Chrome"), ("Edge", "Microsoft/Edge"), ("Brave", "BraveSoftware/Brave-Browser")] {
        de_un_navegador(&local.join(d).join("User Data"), de, idioma, &mut l);
    }
    en_orden(l)
}

fn de_un_navegador(datos: &Path, de: &'static str, idioma: Idioma, l: &mut Vec<Extension>) {
    let numeros = |v: &str| v.split(['.', '_']).map(|x| x.parse().unwrap_or(0)).collect::<Vec<u32>>();
    for d in carpetas(datos).flat_map(|perfil| carpetas(&perfil.join("Extensions"))) {
        let id = ultimo(&d);
        // Los de la tienda son 32 letras; lo demás son restos.
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_lowercase()) {
            continue;
        }
        let Some(e) = carpetas(&d).max_by_key(|v| numeros(&ultimo(v))).and_then(|v| leer(&v, id, de, idioma)) else { continue };
        match l.iter_mut().find(|x| x.id == e.id) {
            Some(x) if numeros(&x.version) < numeros(&e.version) => *x = e,
            Some(_) => {}
            None => l.push(e),
        }
    }
}

/// Todo lo de una carpeta: su ruta y la de dentro.
fn archivos(d: &Path, dentro: &str, l: &mut Vec<(PathBuf, String)>) -> Result<()> {
    for e in std::fs::read_dir(d)? {
        let e = e?;
        let ruta = format!("{dentro}{}", e.file_name().to_string_lossy());
        match e.file_type()? {
            t if t.is_dir() => archivos(&e.path(), &format!("{ruta}/"), l)?,
            t if t.is_file() => l.push((e.path(), ruta)),
            _ => {} // los enlaces, no
        }
    }
    Ok(())
}

/// Copia una a la carpeta de la caja, en lugar de la que hubiera con ese `id`. Se da cómo se llama.
pub fn anadir(en: &Path, de: &Path, id: Option<&str>, idioma: Idioma) -> Result<Extension> {
    std::fs::create_dir_all(en)?;
    let aparte = en.join(format!(".nueva{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&aparte);
    let r = preparar(en, &aparte, de, id, idioma);
    let _ = std::fs::remove_dir_all(&aparte);
    r
}

fn preparar(en: &Path, aparte: &Path, de: &Path, id: Option<&str>, idioma: Idioma) -> Result<Extension> {
    let mut l = vec![];
    if de.is_dir() {
        archivos(de, "", &mut l)?;
    } else {
        let c = cabeza(de);
        // Un .crx es un .zip con la firma delante.
        let que = if c.starts_with(b"Cr24") { Some(Formato::Zip) } else { comprimidos::formato(&c) };
        l = comprimidos::sacar(de, que.context(NO)?, &aparte.join("dentro"), &mut { TOPE }, |_| true)?;
    }
    // Puede venir dentro de otra carpeta.
    let raiz = l.iter().filter_map(|(_, r)| r.strip_suffix("manifest.json").filter(|d| d.is_empty() || d.ends_with('/'))).min_by_key(|d| d.len()).context(NO)?.to_owned();
    let lista = aparte.join("lista");
    let mut total = 0;
    for (a, r) in &l {
        let Some(r) = r.strip_prefix(raiz.as_str()) else { continue };
        // La firma de la tienda ya no vale en una copia, y con ella dentro no se deja cargar.
        if r.starts_with("_metadata/") || !Path::new(r).components().all(|c| matches!(c, Component::Normal(_))) || r.contains(':') {
            continue;
        }
        total += a.metadata()?.len();
        ensure!(total <= TOPE, "Esa extensión es demasiado grande");
        let a_donde = lista.join(r);
        std::fs::create_dir_all(a_donde.parent().unwrap())?;
        std::fs::copy(a, a_donde).context("No he podido guardar la extensión")?;
    }
    let id = id.map_or_else(
        || {
            let n: String = de.file_stem().unwrap_or_default().to_string_lossy().chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).take(40).collect();
            // Las que empiezan por punto son las nuestras de paso.
            if n.is_empty() { "extension".into() } else { n }
        },
        str::to_owned,
    );
    ensure!(leer(&lista, id.clone(), "", idioma).is_some(), NO);
    let fin = en.join(&id);
    if fin.exists() {
        std::fs::remove_dir_all(&fin)?;
    }
    std::fs::rename(&lista, &fin).context("No he podido guardar la extensión")?;
    leer(&fin, id, "", idioma).context(NO)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::io::Write;

    fn carpeta(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ext-{n}{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn poner(d: &Path, r: &str, t: &str) {
        let a = d.join(r);
        std::fs::create_dir_all(a.parent().unwrap()).unwrap();
        std::fs::write(a, t).unwrap();
    }

    const M: &str = r#"{"manifest_version":3,"name":"__MSG_Nombre__","version":"1.10","default_locale":"en","options_ui":{"page":"/op.html"}}"#;

    #[test]
    fn se_copian_de_un_navegador() {
        let d = carpeta("nav");
        let id = "abcdefghijklmnopabcdefghijklmnop";
        for v in ["1.9_0", "1.10_0"] {
            let p = format!("User Data/Default/Extensions/{id}/{v}");
            poner(&d, &format!("{p}/manifest.json"), &M.replace("1.10", v.trim_end_matches("_0")));
            poner(&d, &format!("{p}/_locales/en/messages.json"), "\u{feff}{\"nombre\":{\"message\":\"Test\"}}");
            poner(&d, &format!("{p}/_locales/es/messages.json"), r#"{"nombre":{"message":"Prueba"}}"#);
            poner(&d, &format!("{p}/_metadata/verified_contents.json"), "[]");
        }
        poner(&d, "User Data/Default/Extensions/ponmlkjihgfedcbaponmlkjihgfedcba/1_0/manifest.json", r#"{"manifest_version":3,"name":"Tema","version":"1","theme":{}}"#);
        poner(&d, "User Data/Default/Extensions/Temp/1/manifest.json", M);
        let mut l = vec![];
        de_un_navegador(&d.join("User Data"), "Chrome", Idioma::Espanol, &mut l);
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].nombre.as_str(), l[0].version.as_str(), l[0].opciones.as_deref()), ("Prueba", "1.10", Some("op.html")));
        let en = d.join("extensiones");
        anadir(&en, &l[0].ruta, Some(&l[0].id), Idioma::Ingles).unwrap();
        anadir(&en, &l[0].ruta, Some(&l[0].id), Idioma::Ingles).unwrap();
        let p = puestas(&en, Idioma::Japones);
        assert_eq!((p.len(), p[0].nombre.as_str(), p[0].id.as_str()), (1, "Test", id));
        assert!(!en.join(id).join("_metadata").exists());
        assert_eq!(std::fs::read_dir(&en).unwrap().count(), 1);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn se_sacan_de_un_archivo() {
        let d = carpeta("zip");
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
        for (n, t) in [("mia/manifest.json", M), ("mia/a/b.js", "1"), ("mia/../../fuera.js", "1"), ("otro.txt", "1")] {
            z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(t.as_bytes()).unwrap();
        }
        let z = z.finish().unwrap().into_inner();
        std::fs::write(d.join("mi ext.zip"), &z).unwrap();
        std::fs::write(d.join("firmada.crx"), [b"Cr24\x03\0\0\0\x05\0\0\0firma".as_slice(), &z].concat()).unwrap();
        std::fs::write(d.join("nada.zip"), b"hola").unwrap();
        let en = d.join("extensiones");
        for (a, id) in [("mi ext.zip", "mi_ext"), ("firmada.crx", "firmada")] {
            let e = anadir(&en, &d.join(a), None, Idioma::Espanol).unwrap();
            // Sin sus textos, al menos se sabe cuál es.
            assert_eq!((e.id.as_str(), e.nombre.as_str()), (id, id));
            assert!(en.join(id).join("a/b.js").exists() && !en.join(id).join("otro.txt").exists());
        }
        assert!(anadir(&en, &d.join("nada.zip"), None, Idioma::Espanol).is_err());
        assert!(!d.join("fuera.js").exists());
        assert_eq!(puestas(&en, Idioma::Espanol).len(), 2);
        std::fs::remove_dir_all(d).unwrap();
    }
}
