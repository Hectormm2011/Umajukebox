//! Las versiones nuevas: se publican en GitHub, y la app instalada se actualiza con el .msi de allí.

use crate::red::WEB;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{io::{Read, Write}, os::windows::process::CommandExt, path::{Path, PathBuf}, time::Duration};

/// «usuario/repositorio». Vacío: la app no busca versiones.
pub const REPO: &str = "Hectormm2011/Umajukebox";
const TOPE: u64 = 500 << 20;

#[derive(Clone, Debug, PartialEq)]
pub struct Nueva {
    pub version: String,
    /// La página donde se cuenta qué trae.
    pub pagina: String,
    msi: String,
    sha256: String,
}

fn numeros(v: &str) -> Option<[u32; 3]> {
    let mut l = v.trim().trim_start_matches(['v', 'V']).split('.').map(|n| n.parse().ok());
    let r = [l.next()??, l.next().unwrap_or(Some(0))?, l.next().unwrap_or(Some(0))?];
    l.next().is_none().then_some(r)
}

/// La última publicada, si es más nueva que esta.
pub fn mirar() -> Result<Option<Nueva>> {
    if REPO.is_empty() {
        return Ok(None);
    }
    let mut r = WEB.get(format!("https://api.github.com/repos/{REPO}/releases/latest")).header("Accept", "application/vnd.github+json").call()?;
    if r.status().as_u16() == 404 {
        return Ok(None); // todavía no hay ninguna
    }
    ensure!(r.status().is_success(), "GitHub respondió {}", r.status().as_u16());
    Ok(leer(&r.body_mut().read_json()?, REPO, env!("CARGO_PKG_VERSION")))
}

fn leer(v: &Value, repo: &str, esta: &str) -> Option<Nueva> {
    let version = v["tag_name"].as_str()?.trim_start_matches(['v', 'V']).to_owned();
    if numeros(&version)? <= numeros(esta)? {
        return None;
    }
    let a = v["assets"].as_array()?.iter().find(|a| a["name"].as_str().is_some_and(|n| n.to_lowercase().ends_with(".msi")))?;
    let msi = a["browser_download_url"].as_str()?.to_owned();
    let sha256 = a["digest"].as_str()?.strip_prefix("sha256:")?.to_lowercase();
    // Solo de su sitio, y solo si se puede comprobar.
    let bien = msi.starts_with(&format!("https://github.com/{repo}/releases/download/")) && sha256.len() == 64;
    bien.then(|| Nueva { pagina: format!("https://github.com/{repo}/releases/tag/{}", v["tag_name"].as_str().unwrap()), version, msi, sha256 })
}

/// Baja el instalador y comprueba que es el publicado. `avance`: de 0 a 1.
pub fn bajar(n: &Nueva, avance: impl Fn(f32)) -> Result<PathBuf> {
    bajar_a(&n.msi, &n.sha256, &std::env::temp_dir().join("umajukebox-actualizar"), avance)
}

fn bajar_a(url: &str, sha256: &str, carpeta: &Path, avance: impl Fn(f32)) -> Result<PathBuf> {
    const FALLO: &str = "No he podido bajar la versión nueva";
    let _ = std::fs::remove_dir_all(carpeta);
    std::fs::create_dir_all(carpeta).context(FALLO)?;
    let ruta = carpeta.join("Umajukebox.msi");
    let mut r = WEB.get(url).config().timeout_global(Some(Duration::from_secs(3600))).build().call().context(FALLO)?;
    ensure!(r.status().is_success(), "{FALLO} ({})", r.status().as_u16());
    let total = r.body().content_length().unwrap_or(0).max(1);
    let (mut lee, mut f, mut h) = (r.body_mut().as_reader().take(TOPE), std::fs::File::create(&ruta).context(FALLO)?, Sha256::new());
    let (mut b, mut van) = (vec![0; 256 << 10], 0u64);
    loop {
        let n = lee.read(&mut b).context(FALLO)?;
        if n == 0 {
            break;
        }
        h.update(&b[..n]);
        f.write_all(&b[..n]).context(FALLO)?;
        van += n as u64;
        avance((van as f32 / total as f32).min(1.0));
    }
    let suma: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if suma != sha256 {
        drop(f);
        let _ = std::fs::remove_file(&ruta);
        anyhow::bail!("La versión nueva ha llegado dañada: prueba otra vez");
    }
    Ok(ruta)
}

/// Cuando esta app se cierre, instala la nueva, que al acabar se abre sola.
pub fn instalar(msi: &Path) -> Result<()> {
    const SIN_CONSOLA: u32 = 0x0800_0000;
    let ruta = msi.to_string_lossy().replace('\'', "''");
    let orden = format!("Wait-Process -Id {} -Timeout 60 -ErrorAction SilentlyContinue; Start-Process msiexec.exe -ArgumentList '/i \"{ruta}\" /passive'", std::process::id());
    std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &orden])
        .creation_flags(SIN_CONSOLA)
        .spawn()
        .context("No he podido abrir el instalador")?;
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use serde_json::json;

    fn ficha(tag: &str, url: &str, digest: &str) -> Value {
        json!({"tag_name": tag, "assets": [{"name": "LEEME.txt"}, {"name": "Umajukebox.msi", "browser_download_url": url, "digest": digest}]})
    }

    #[test]
    fn solo_las_mas_nuevas_y_de_su_sitio() {
        let (url, d) = ("https://github.com/a/b/releases/download/v1.10.0/Umajukebox.msi", format!("sha256:{}", "ab".repeat(32)));
        assert_eq!(leer(&ficha("v1.10.0", url, &d), "a/b", "1.9.3").unwrap().version, "1.10.0");
        for v in ["1.10.0", "1.10.1", "2.0.0"] {
            assert_eq!(leer(&ficha("v1.10.0", url, &d), "a/b", v), None);
        }
        assert_eq!(leer(&ficha("v1.10.0", "https://malo.com/x.msi", &d), "a/b", "1.0.0"), None);
        assert_eq!(leer(&ficha("v1.10.0", url, ""), "a/b", "1.0.0"), None);
        assert_eq!(leer(&ficha("prueba", url, &d), "a/b", "1.0.0"), None);
    }

    #[test]
    fn se_comprueba_lo_que_llega() {
        let s = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x.msi", s.local_addr().unwrap());
        std::thread::spawn(move || {
            for c in s.incoming() {
                let mut c = c.unwrap();
                let _ = c.read(&mut [0; 2000]);
                let _ = c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nhola");
            }
        });
        let d = std::env::temp_dir().join(format!("bajar{}", std::process::id()));
        let suma: String = Sha256::digest(b"hola").iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(std::fs::read(bajar_a(&url, &suma, &d, |_| {}).unwrap()).unwrap(), b"hola");
        assert!(bajar_a(&url, &"0".repeat(64), &d, |_| {}).unwrap_err().to_string().contains("dañada"));
        assert!(!d.join("Umajukebox.msi").exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    /// Instala de verdad: INSTALADOR es la ruta del .msi.
    #[test]
    #[ignore]
    fn abre_el_instalador() {
        instalar(Path::new(&std::env::var("INSTALADOR").unwrap())).unwrap();
    }
}
