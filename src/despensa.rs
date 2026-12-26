use crate::preparar::{Grupo, extractor};
use anyhow::{Context, Result, bail};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{ChildStdin, ChildStdout, Stdio},
    sync::{Mutex, atomic::{AtomicU32, Ordering}},
    time::SystemTime,
};

const TOPE: u64 = 200 << 20;
const OCIOSO: &str = "60";

pub struct Despensa {
    base: PathBuf,
    ayudante: Mutex<Option<Ayudante>>,
    pub ultima: AtomicU32,
}

struct Ayudante {
    region: String,
    entrada: ChildStdin,
    salida: BufReader<ChildStdout>,
    _grupo: Option<Grupo>,
}

pub fn cache(base: &Path) -> PathBuf {
    base.join("modelos/cache")
}

impl Despensa {
    pub fn nueva(base: &Path) -> Self {
        let (d, v) = (cache(base), concat!(env!("CARGO_PKG_VERSION"), "-2"));
        if std::fs::read_to_string(d.join("version")).ok().as_deref() != Some(v) {
            let _ = std::fs::remove_dir_all(&d);
            let _ = std::fs::create_dir_all(&d).and_then(|_| std::fs::write(d.join("version"), v));
        }
        Self { base: base.into(), ayudante: Mutex::default(), ultima: AtomicU32::new(0) }
    }

    pub fn traer(&self, region: &str, juego: &str, cual: &str, vez: u32) -> Result<PathBuf> {
        self.traer_con(region, juego, cual, vez, &[])
    }

    pub fn traer_con(&self, region: &str, juego: &str, cual: &str, vez: u32, mods: &[(String, PathBuf)]) -> Result<PathBuf> {
        let (carpeta, nombre) = cual.split_once('/').unwrap_or(("", cual));
        let como = if mods.is_empty() {
            nombre.to_owned()
        } else {
            let mut h = DefaultHasher::new();
            for (a, r) in mods {
                (a, r, r.metadata().ok().map(|m| (m.len(), m.modified().ok()))).hash(&mut h);
            }
            format!("{nombre}~{:016x}", h.finish())
        };
        let pedido = if mods.is_empty() {
            cual.to_owned()
        } else {
            let l: Vec<String> = mods.iter().map(|(a, r)| format!("{a}|{}", r.display())).collect();
            format!("{cual}\t{como}\t{}", l.join("\t"))
        };
        let cual = format!("{carpeta}/{como}");
        let archivo = if cual.starts_with("letras/") { format!("{cual}.json") } else { format!("{cual}.glb") };
        let entero = self.base.join("modelos").join(region).join("jukebox").join(&archivo);
        if mods.is_empty() && entero.exists() {
            return Ok(entero);
        }
        let ruta = cache(&self.base).join(region).join(&archivo);
        let guardado = || std::fs::File::options().write(true).open(&ruta).map(|f| f.set_modified(SystemTime::now())).is_ok();
        if guardado() {
            return Ok(ruta);
        }
        let mut a = self.ayudante.lock().unwrap_or_else(|e| e.into_inner());
        if guardado() {
            return Ok(ruta);
        }
        if archivo.ends_with(".glb") && self.ultima.load(Ordering::Relaxed) != vez {
            bail!("ya no hace falta");
        }
        self.preguntar(&mut a, region, juego, &pedido)?;
        hacer_sitio(&cache(&self.base), TOPE);
        Ok(ruta)
    }

    pub fn identificar(&self, region: &str, juego: &str, l: &[(PathBuf, String)]) -> Result<Vec<Option<String>>> {
        let mut a = self.ayudante.lock().unwrap_or_else(|e| e.into_inner());
        let mut r = vec![];
        for l in l.chunks(200) {
            let r1 = self.preguntar(&mut a, region, juego, &format!("mods\t{}", serde_json::to_string(l)?))?;
            r.extend(serde_json::from_str::<Vec<Option<String>>>(&r1).context("No he podido leer los modelos del juego")?);
        }
        Ok(r)
    }

    fn preguntar(&self, a: &mut Option<Ayudante>, region: &str, juego: &str, pedido: &str) -> Result<String> {
        for intento in 0..2 {
            if a.as_ref().is_none_or(|a| a.region != region) {
                *a = Some(self.abrir(region, juego)?);
            }
            match a.as_mut().unwrap().pedir(pedido) {
                Ok(r) if r.starts_with("@ok") => return Ok(r[3..].trim().into()),
                Ok(r) => bail!("No he podido sacarlo del juego: {}", r.trim_start_matches("@no ")),
                Err(e) => {
                    *a = None;
                    if intento == 1 {
                        return Err(e);
                    }
                }
            }
        }
        unreachable!()
    }

    fn abrir(&self, region: &str, juego: &str) -> Result<Ayudante> {
        let mut c = extractor(&self.base).context("Falta el extractor de modelos")?;
        c.args(["--servir", OCIOSO, "--salida"]).arg(cache(&self.base));
        if juego.is_empty() { c.args(["--juego", region]) } else { c.args(["--datos", juego]) };
        let mut hijo = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().context("No he podido abrir el extractor de modelos")?;
        let grupo = Grupo::con(&hijo);
        Ok(Ayudante { region: region.into(), entrada: hijo.stdin.take().unwrap(), salida: BufReader::new(hijo.stdout.take().unwrap()), _grupo: grupo })
    }
}

impl Ayudante {
    fn pedir(&mut self, cual: &str) -> Result<String> {
        const FALLO: &str = "No he podido leer los modelos del juego";
        writeln!(self.entrada, "{cual}").context(FALLO)?;
        let mut l = String::new();
        while !l.starts_with('@') {
            l.clear();
            if self.salida.read_line(&mut l).context(FALLO)? == 0 {
                bail!(FALLO);
            }
        }
        Ok(l.trim().into())
    }
}

fn hacer_sitio(cache: &Path, tope: u64) {
    let hijos = |d: PathBuf| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path());
    let mut l: Vec<_> = hijos(cache.into())
        .flat_map(hijos)
        .flat_map(hijos)
        .filter(|p| p.extension().is_some_and(|e| e == "glb"))
        .filter_map(|p| p.metadata().ok().and_then(|m| Some((m.modified().ok()?, m.len(), p))))
        .collect();
    l.sort();
    let mut queda: u64 = l.iter().map(|x| x.1).sum();
    for (_, n, p) in l {
        if queda <= tope {
            break;
        }
        if std::fs::remove_file(p).is_ok() {
            queda -= n;
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_quitan_los_mas_antiguos() {
        let d = std::env::temp_dir().join(format!("despensa{}", std::process::id()));
        let c = d.join("jp/chibis");
        std::fs::create_dir_all(&c).unwrap();
        std::fs::write(d.join("version"), "1").unwrap();
        for i in 0..5u64 {
            let p = c.join(format!("{i}.glb"));
            std::fs::write(&p, [0; 100]).unwrap();
            let cuando = SystemTime::now() - std::time::Duration::from_secs(if i == 0 { 0 } else { 100 - i });
            std::fs::File::options().write(true).open(p).unwrap().set_modified(cuando).unwrap();
        }
        hacer_sitio(&d, 250);
        let mut l: Vec<_> = std::fs::read_dir(&c).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        l.sort();
        assert_eq!(l, ["0.glb", "4.glb"]);
        assert!(d.join("version").exists());
        std::fs::remove_dir_all(d).unwrap();
    }
}
