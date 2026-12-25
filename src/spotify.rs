//! Spotify con la API oficial. Hace falta Premium y un "Client ID" que cada persona crea
//! en developer.spotify.com; aquí no hay ninguna contraseña ni clave secreta (PKCE).
//! El permiso concedido se guarda en el Administrador de credenciales de Windows.

use crate::{
    cancion::{Cancion, Fuente},
    red::{WEB, codificar, parametro},
};
use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    net::TcpListener,
    time::{Duration, Instant},
};

pub const REDIRECCION: &str = "http://127.0.0.1:8898/callback";
const PERMISOS: &str = "user-read-playback-state user-modify-playback-state playlist-read-private playlist-read-collaborative user-library-read";

pub struct Spotify {
    id: String,
    acceso: Option<(String, Instant)>,
}

#[derive(Clone, Debug)]
pub struct Lista {
    pub id: String,
    pub nombre: String,
}

#[derive(Clone, Debug, Default)]
pub struct Sonando {
    pub uri: String,
    pub segundo: f32,
    pub duracion: f32,
    pub sonando: bool,
}

/// La respuesta de Spotify llega a este ordenador; la marca demuestra que es a nuestra pregunta.
fn esperar_permiso(oido: &TcpListener, marca: &str, espera: Duration) -> Result<String> {
    let limite = Instant::now() + espera;
    loop {
        if Instant::now() > limite {
            bail!("Se acabó el tiempo para dar permiso");
        }
        let Ok((mut c, _)) = oido.accept() else {
            std::thread::sleep(Duration::from_millis(150));
            continue;
        };
        c.set_nonblocking(false)?;
        c.set_read_timeout(Some(Duration::from_secs(3)))?;
        // Entera: si se cierra con algo sin leer, el navegador da error en vez de enseñar la respuesta.
        let (mut b, mut n) = ([0; 8192], 0);
        while !b[..n].ends_with(b"\r\n\r\n")
            && let Ok(k @ 1..) = c.read(&mut b[n..])
        {
            n += k;
        }
        let texto = String::from_utf8_lossy(&b[..n]);
        let ruta = texto.split_whitespace().nth(1).unwrap_or_default();
        let vale = ruta.starts_with("/callback?") && parametro(ruta, "state").as_deref() == Some(marca);
        let mensaje = if !vale { "Aquí no hay nada" } else if parametro(ruta, "code").is_some() { "¡Listo! Ya puedes volver a Umajukebox." } else { "No se ha dado permiso." };
        let _ = write!(c, "HTTP/1.1 {}\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n<body style='font:22px sans-serif;text-align:center;padding-top:20vh'>{mensaje}", if vale { "200 OK" } else { "404 Not Found" });
        if vale {
            return parametro(ruta, "code").context("No se ha dado permiso en Spotify");
        }
    }
}

fn al_azar() -> String {
    BASE64_URL_SAFE_NO_PAD.encode((0..48).map(|_| rand::random::<u8>()).collect::<Vec<_>>())
}

impl Spotify {
    pub fn nuevo(id: &str) -> Self {
        Self { id: id.trim().into(), acceso: None }
    }

    pub fn conectado(&self) -> bool {
        !self.id.is_empty() && credencial::leer().is_some()
    }

    /// Abre el navegador para que la persona dé permiso y espera la respuesta.
    pub fn conectar(&mut self) -> Result<()> {
        if self.id.len() != 32 || !self.id.bytes().all(|b| b.is_ascii_hexdigit()) {
            bail!("El Client ID son 32 letras y números");
        }
        let oido = TcpListener::bind("127.0.0.1:8898").context("El puerto 8898 está ocupado")?;
        oido.set_nonblocking(true)?;
        let (secreto, marca) = (al_azar(), al_azar());
        let reto = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(secreto.as_bytes()));
        crate::abrir_web(&format!(
            "https://accounts.spotify.com/authorize?client_id={}&response_type=code&redirect_uri={}&state={marca}&scope={}&code_challenge_method=S256&code_challenge={reto}",
            self.id,
            codificar(REDIRECCION),
            codificar(PERMISOS)
        ));
        let codigo = esperar_permiso(&oido, &marca, Duration::from_secs(300))?;
        self.pedir_acceso(&[
            ("grant_type", "authorization_code"),
            ("code", &codigo),
            ("redirect_uri", REDIRECCION),
            ("client_id", &self.id.clone()),
            ("code_verifier", &secreto),
        ])
    }

    fn pedir_acceso(&mut self, datos: &[(&str, &str)]) -> Result<()> {
        let mut r = WEB.post("https://accounts.spotify.com/api/token").send_form(datos.iter().copied())?;
        let bien = r.status().is_success();
        let v: Value = r.body_mut().read_json()?;
        if !bien {
            if v["error"] == "invalid_grant" {
                credencial::borrar();
            }
            bail!("Spotify no ha dado acceso: {}", v["error_description"].as_str().unwrap_or("error desconocido"));
        }
        if let Some(t) = v["refresh_token"].as_str() {
            credencial::guardar(t)?;
        }
        let dura = Duration::from_secs(v["expires_in"].as_u64().unwrap_or(3600).saturating_sub(60));
        self.acceso = Some((v["access_token"].as_str().context("respuesta sin acceso")?.into(), Instant::now() + dura));
        Ok(())
    }

    pub fn desconectar(&mut self) {
        credencial::borrar();
        self.acceso = None;
    }

    fn acceso(&mut self) -> Result<String> {
        if self.acceso.as_ref().is_none_or(|(_, hasta)| Instant::now() > *hasta) {
            let t = credencial::leer().context("Conecta tu cuenta de Spotify en el menú")?;
            self.pedir_acceso(&[("grant_type", "refresh_token"), ("refresh_token", &t), ("client_id", &self.id.clone())])?;
        }
        Ok(self.acceso.as_ref().unwrap().0.clone())
    }

    fn api(&mut self, metodo: &str, ruta: &str, cuerpo: Option<Value>) -> Result<Value> {
        let permiso = format!("Bearer {}", self.acceso()?);
        let url = format!("https://api.spotify.com/v1{ruta}");
        let mut r = match (metodo, cuerpo) {
            ("GET", _) => WEB.get(&url).header("Authorization", &permiso).call()?,
            ("PUT", Some(c)) => WEB.put(&url).header("Authorization", &permiso).send_json(&c)?,
            ("PUT", None) => WEB.put(&url).header("Authorization", &permiso).send_empty()?,
            _ => WEB.post(&url).header("Authorization", &permiso).send_empty()?,
        };
        let estado = r.status().as_u16();
        let texto = r.body_mut().read_to_string().unwrap_or_default();
        let v: Value = serde_json::from_str(&texto).unwrap_or(Value::Null);
        match estado {
            200..=299 => Ok(v),
            401 => {
                self.acceso = None;
                Err(anyhow!("Spotify pide volver a conectar la cuenta"))
            }
            429 => Err(anyhow!("Spotify pide esperar un poco")),
            _ if v["error"]["reason"] == "PREMIUM_REQUIRED" => Err(anyhow!("Spotify solo deja hacer esto con Premium")),
            _ => Err(anyhow!("Spotify: {}", v["error"]["message"].as_str().unwrap_or("error desconocido"))),
        }
    }

    pub fn buscar(&mut self, texto: &str) -> Result<Vec<Cancion>> {
        // Desde febrero de 2026 no se pueden pedir más de 10 de una vez.
        let v = self.api("GET", &format!("/search?type=track&limit=10&q={}", codificar(texto)), None)?;
        Ok(canciones(&v["tracks"]["items"]))
    }

    pub fn listas(&mut self) -> Result<Vec<Lista>> {
        let v = self.api("GET", "/me/playlists?limit=50", None)?;
        let mut r = vec![Lista { id: String::new(), nombre: "♥".into() }];
        r.extend(v["items"].as_array().into_iter().flatten().filter_map(|l| {
            Some(Lista {
                id: l["id"].as_str()?.into(),
                nombre: l["name"].as_str()?.into(),
            })
        }));
        Ok(r)
    }

    pub fn de_lista(&mut self, id: &str) -> Result<Vec<Cancion>> {
        let ruta = if id.is_empty() { "/me/tracks".into() } else { format!("/playlists/{}/items", codificar(id)) };
        let mut r = vec![];
        for i in 0..40 {
            let v = self.api("GET", &format!("{ruta}?limit=50&offset={}", i * 50), None)?;
            r.extend(canciones(&v["items"]));
            if v["next"].is_null() {
                break;
            }
        }
        Ok(r)
    }

    pub fn nombre_de_lista(&mut self, id: &str) -> Result<String> {
        if id.is_empty() {
            return Ok("♥ Spotify".into());
        }
        Ok(self.api("GET", &format!("/playlists/{}?fields=name", codificar(id)), None)?["name"].as_str().unwrap_or("Spotify").into())
    }

    /// Pone una canción en el Spotify que haya abierto. Si no hay ninguno, abre la web y espera.
    pub fn poner(&mut self, uri: &str) -> Result<()> {
        let mut aparato = self.aparato()?;
        if aparato.is_none() {
            crate::abrir_web("https://open.spotify.com/");
            for _ in 0..12 {
                std::thread::sleep(Duration::from_millis(2500));
                aparato = self.aparato()?;
                if aparato.is_some() {
                    break;
                }
            }
        }
        let a = aparato.context("Abre Spotify (la app o open.spotify.com) y vuelve a pedirla")?;
        self.api("PUT", &format!("/me/player/play?device_id={}", codificar(&a)), Some(json!({"uris": [uri]}))).map(drop)
    }

    fn aparato(&mut self) -> Result<Option<String>> {
        let v = self.api("GET", "/me/player/devices", None)?;
        let d = v["devices"].as_array().cloned().unwrap_or_default();
        let sirve = |x: &&Value| x["is_restricted"] != true && x["id"].is_string();
        let elegido = d.iter().filter(sirve).max_by_key(|x| (x["is_active"] == true, x["type"] == "Computer"));
        Ok(elegido.and_then(|x| x["id"].as_str().map(Into::into)))
    }

    pub fn pausa(&mut self, si: bool) -> Result<()> {
        self.api("PUT", if si { "/me/player/pause" } else { "/me/player/play" }, None).map(drop)
    }

    pub fn ir(&mut self, s: f32) -> Result<()> {
        self.api("PUT", &format!("/me/player/seek?position_ms={}", (s * 1000.0) as u32), None).map(drop)
    }

    pub fn volumen(&mut self, v: f32) -> Result<()> {
        self.api("PUT", &format!("/me/player/volume?volume_percent={}", (v * 100.0).round() as u32), None).map(drop)
    }

    pub fn estado(&mut self) -> Result<Sonando> {
        let v = self.api("GET", "/me/player", None)?;
        let i = &v["item"];
        Ok(Sonando {
            // Spotify puede sustituir una canción por otra edición: la pedida va en linked_from.
            uri: i["linked_from"]["uri"].as_str().or(i["uri"].as_str()).unwrap_or_default().into(),
            segundo: v["progress_ms"].as_f64().unwrap_or(0.0) as f32 / 1000.0,
            duracion: i["duration_ms"].as_f64().unwrap_or(0.0) as f32 / 1000.0,
            sonando: v["is_playing"] == true,
        })
    }
}

fn canciones(v: &Value) -> Vec<Cancion> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| {
            // En las listas cada canción va dentro de "item" (antes "track").
            let c = [&x["item"], &x["track"], x].into_iter().find(|c| c.is_object())?;
            let uri = c["uri"].as_str().filter(|u| u.starts_with("spotify:track:"))?;
            let artistas: Vec<&str> = c["artists"].as_array()?.iter().filter_map(|a| a["name"].as_str()).collect();
            Some(Cancion {
                fuente: Fuente::Spotify(uri.into()),
                titulo: c["name"].as_str()?.into(),
                artista: artistas.join(", "),
                album: c["album"]["name"].as_str().unwrap_or_default().into(),
                duracion: c["duration_ms"].as_f64().unwrap_or(0.0) as f32 / 1000.0,
                portada: c["album"]["images"][0]["url"].as_str().map(Into::into),
                de: None,
            })
        })
        .collect()
}

mod credencial {
    use windows::{
        Win32::Security::Credentials::{
            CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
        },
        core::{PWSTR, w},
    };
    const NOMBRE: windows::core::PCWSTR = w!("Umajukebox/Spotify");

    pub fn guardar(t: &str) -> anyhow::Result<()> {
        let mut nombre: Vec<u16> = "Umajukebox/Spotify\0".encode_utf16().collect();
        let mut dato = t.as_bytes().to_vec();
        let c = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(nombre.as_mut_ptr()),
            CredentialBlobSize: dato.len() as u32,
            CredentialBlob: dato.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        unsafe { CredWriteW(&c, 0) }?;
        Ok(())
    }

    pub fn leer() -> Option<String> {
        unsafe {
            let mut p = std::ptr::null_mut();
            CredReadW(NOMBRE, CRED_TYPE_GENERIC, None, &mut p).ok()?;
            let b = std::slice::from_raw_parts((*p).CredentialBlob, (*p).CredentialBlobSize as usize).to_vec();
            CredFree(p.cast());
            String::from_utf8(b).ok()
        }
    }

    pub fn borrar() {
        let _ = unsafe { CredDeleteW(NOMBRE, CRED_TYPE_GENERIC, None) };
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn reto_del_rfc_7636() {
        let v = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(v)), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(al_azar().len(), 64);
    }

    #[test]
    fn solo_vale_la_respuesta_a_nuestra_pregunta() {
        let responder = |rutas: &'static [&'static str]| {
            let oido = TcpListener::bind("127.0.0.1:0").unwrap();
            let puerto = oido.local_addr().unwrap().port();
            oido.set_nonblocking(true).unwrap();
            let h = std::thread::spawn(move || esperar_permiso(&oido, "mia", Duration::from_secs(5)));
            let r: Vec<String> = rutas
                .iter()
                .map(|r| {
                    let mut c = std::net::TcpStream::connect(("127.0.0.1", puerto)).unwrap();
                    write!(c, "GET {r} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                    let mut s = String::new();
                    c.read_to_string(&mut s).unwrap();
                    s
                })
                .collect();
            (r, h.join().unwrap())
        };
        let (r, codigo) = responder(&["/favicon.ico", "/callback?code=malo&state=otra", "/callback?code=a%2Fb&state=mia"]);
        assert!(r[0].contains("404") && r[1].contains("404") && r[2].contains("200 OK"));
        assert_eq!(codigo.unwrap(), "a/b");
        assert!(responder(&["/callback?error=access_denied&state=mia"]).1.is_err());
    }

    #[test]
    #[ignore = "usa internet"]
    fn spotify_contesta() {
        let mut s = Spotify::nuevo("00000000000000000000000000000000");
        let e = s.pedir_acceso(&[("grant_type", "authorization_code"), ("code", "x"), ("client_id", "00000000000000000000000000000000")]);
        println!("{}", e.unwrap_err());
    }

    #[test]
    fn lee_busquedas_y_listas() {
        let t = json!({"uri":"spotify:track:1","name":"A","artists":[{"name":"X"},{"name":"Y"}],"duration_ms":61000,
                       "album":{"name":"D","images":[{"url":"u"}]}});
        let suelta = canciones(&json!([t]));
        assert_eq!(suelta[0].artista, "X, Y");
        assert_eq!(suelta[0].duracion, 61.0);
        assert_eq!(canciones(&json!([{"item": t}, {"track": t}, {"item": null, "track": null}])).len(), 2);
    }
}
