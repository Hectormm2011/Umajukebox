//! Amigos: quién es cada uno y los mensajes que se mandan. No hay servidor propio: los mensajes pasan por
//! ntfy.sh, un servicio gratuito y sin cuentas que los guarda unas horas, y van cifrados de extremo a extremo.
//!
//! Cada uno tiene un par de claves X25519, y su ID es el resumen de la pública: quien conteste con otra clave
//! no da el mismo ID, así que nadie puede hacerse pasar por él. El buzón también sale del ID.

use crate::{cancion::{Cancion, Fuente, Playlist}, red::WEB};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce, aead::{Aead, Payload}};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    sync::{Arc, LazyLock, atomic::{AtomicU64, Ordering}},
    time::Duration,
};
use x25519_dalek::{PublicKey, StaticSecret};

const SERVIDOR: &str = "https://ntfy.sh";
/// Sin las que se confunden: ni I ni L ni O ni U.
const LETRAS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Lo que guarda los mensajes el servicio: los más viejos son copias.
const CADUCA: u64 = 13 * 3600;
/// Con el cifrado y las letras, cada trozo cabe en los 4096 bytes de un mensaje.
const TROZO: usize = 1900;
const TROZOS: usize = 60;
const CANCIONES: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Estado {
    /// Le he pedido ser amigos y no ha contestado.
    Pedido,
    /// Me lo pide.
    MeLoPide,
    Amigo,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Amigo {
    pub id: String,
    pub nombre: String,
    pub estado: Estado,
    clave: Option<String>,
    /// Cuándo se le pidió por última vez.
    #[serde(default)]
    pedido: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Recibida {
    pub de: String,
    pub canciones: Vec<Compartida>,
    pub nombre: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Amigos {
    secreto: String,
    pub nombre: String,
    pub conectado: bool,
    /// Mandarles de vez en cuando lo que se pone.
    pub compartir: bool,
    pub lista: Vec<Amigo>,
    pub recibidas: Vec<Recibida>,
    /// El último mensaje leído del buzón.
    desde: String,
    vistos: Vec<u64>,
    /// Las playlists que están llegando a trozos.
    #[serde(skip)]
    a_medias: Vec<AMedias>,
}

#[derive(Clone)]
struct AMedias {
    de: String,
    lote: u64,
    trozos: Vec<Option<String>>,
}

impl Default for Amigos {
    fn default() -> Self {
        Self { secreto: String::new(), nombre: String::new(), conectado: true, compartir: true, lista: vec![], recibidas: vec![], desde: String::new(), vistos: vec![], a_medias: vec![] }
    }
}

/// Una canción que también puede poner otro: las de los archivos de un PC no.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Compartida {
    tipo: String,
    id: String,
    titulo: String,
    artista: String,
    #[serde(default)]
    duracion: f32,
    #[serde(default)]
    portada: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
enum Mensaje {
    Hola { nombre: String },
    Acepta { nombre: String },
    Adios,
    Cancion(Compartida),
    Lista { lote: u64, parte: usize, de: usize, datos: String },
}

#[derive(Serialize, Deserialize)]
struct Sobre {
    cuando: u64,
    n: u64,
    m: Mensaje,
}

/// Lo que hay que contarle a la persona.
#[derive(Debug, PartialEq)]
pub enum Novedad {
    Pide(String),
    YaAmigos(String),
    Cancion { de: String, cancion: Compartida },
    Playlist { de: String, nombre: String },
}

/// Un mensaje listo para mandar: el buzón y lo que se echa en él.
pub type Carta = (String, String);

pub fn ahora() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn resumen(partes: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in partes {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p);
    }
    h.finalize().into()
}

fn id_de(publica: &[u8; 32]) -> String {
    let r = resumen(&[b"umajukebox id 1", publica]);
    // 16 letras de 5 bits.
    (0..16)
        .map(|i| {
            let bit = i * 5;
            let par = u16::from_be_bytes([r[bit / 8], r[bit / 8 + 1]]);
            LETRAS[(par >> (11 - bit % 8) & 31) as usize] as char
        })
        .collect()
}

/// Como lo haya escrito: con guiones, en minúsculas o confundiendo la O con el 0.
pub fn leer_id(s: &str) -> Option<String> {
    let s: String = s
        .to_uppercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .map(|c| match c {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect();
    (s.len() == 16 && s.bytes().all(|b| LETRAS.contains(&b))).then_some(s)
}

pub fn bonito(id: &str) -> String {
    id.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c)).collect::<Vec<_>>().join("-")
}

fn buzon(id: &str) -> String {
    let r = resumen(&[b"umajukebox buzon 1", id.as_bytes()]);
    format!("uj{}", r[..20].iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// Lo que escriben otros: corto y sin caracteres raros.
fn limpio(s: &str, n: usize) -> String {
    s.chars().filter(|c| !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).take(n).collect::<String>().trim().into()
}

impl Compartida {
    pub fn nueva(c: &Cancion) -> Option<Self> {
        let (tipo, id) = match &c.fuente {
            Fuente::YouTube(v) => ("yt", v.clone()),
            Fuente::Spotify(u) => ("sp", u.clone()),
            Fuente::Archivo(p) if c.portada.as_ref().is_some_and(|x| x.starts_with("juego:")) => ("juego", p.file_stem()?.to_str()?.to_owned()),
            _ => return None,
        };
        let portada = c.portada.clone().filter(|p| p.starts_with("https://"));
        let r = Self { tipo: tipo.into(), id, titulo: limpio(&c.titulo, 200), artista: limpio(&c.artista, 200), duracion: c.duracion, portada };
        r.valida().then_some(r)
    }

    /// Viene de fuera: solo se acepta lo que se parece a una canción.
    fn valida(&self) -> bool {
        let letras = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        match self.tipo.as_str() {
            "yt" => self.id.len() == 11 && letras(&self.id),
            "sp" => self.id.strip_prefix("spotify:track:").is_some_and(|x| x.len() == 22 && x.bytes().all(|b| b.is_ascii_alphanumeric())),
            "juego" => self.id.len() < 9 && self.id.parse::<u32>().is_ok(),
            _ => false,
        }
    }

    fn sanear(mut self) -> Option<Self> {
        self.valida().then_some(())?;
        (self.titulo, self.artista) = (limpio(&self.titulo, 200), limpio(&self.artista, 200));
        self.duracion = if self.duracion.is_finite() { self.duracion.clamp(0.0, 86400.0) } else { 0.0 };
        // Las carátulas, solo de donde las sirven YouTube y Spotify: la app las descarga sola.
        self.portada = self.portada.filter(|p| {
            let sitio = p.strip_prefix("https://").and_then(|p| p.split('/').next()).unwrap_or_default();
            p.len() < 600 && ["i.ytimg.com", "yt3.ggpht.com", "i.scdn.co"].contains(&sitio) || sitio.strip_suffix(".googleusercontent.com").is_some_and(letras_de_sitio)
        });
        Some(self)
    }

    /// El número de la canción, si es del juego: cada uno la tiene en su PC.
    pub fn del_juego(&self) -> Option<u32> {
        (self.tipo == "juego").then(|| self.id.parse().ok()).flatten()
    }

    pub fn cancion(&self) -> Option<Cancion> {
        let fuente = match self.tipo.as_str() {
            "yt" => Fuente::YouTube(self.id.clone()),
            "sp" => Fuente::Spotify(self.id.clone()),
            _ => return None,
        };
        Some(Cancion { fuente, titulo: self.titulo.clone(), artista: self.artista.clone(), album: String::new(), duracion: self.duracion, portada: self.portada.clone(), de: None })
    }
}

fn letras_de_sitio(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

impl Amigos {
    pub fn leer(ruta: &Path) -> Self {
        let Ok(b) = std::fs::read(ruta) else { return Self::default() };
        serde_json::from_slice(&b).unwrap_or_else(|e| {
            eprintln!("{}: {e}", ruta.display());
            let _ = std::fs::rename(ruta, ruta.with_extension("json.estropeado"));
            Self::default()
        })
    }

    pub fn escribir(&self, ruta: &Path) -> Result<()> {
        if let Some(d) = ruta.parent() {
            std::fs::create_dir_all(d)?;
        }
        let nuevo = ruta.with_extension("json.nuevo");
        std::fs::write(&nuevo, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(nuevo, ruta)?;
        Ok(())
    }

    pub fn empezar(&mut self, nombre: &str) {
        self.secreto = B64.encode(rand::random::<[u8; 32]>());
        self.nombre = limpio(nombre, 30);
        self.conectado = true;
    }

    fn secreta(&self) -> Option<StaticSecret> {
        Some(StaticSecret::from(<[u8; 32]>::try_from(B64.decode(&self.secreto).ok()?).ok()?))
    }

    /// Mi ID; vacío si aún no se ha creado.
    pub fn id(&self) -> String {
        self.secreta().map_or(String::new(), |s| id_de(PublicKey::from(&s).as_bytes()))
    }

    pub fn buzon(&self) -> Option<(String, String)> {
        let id = self.id();
        (!id.is_empty()).then(|| (buzon(&id), if self.desde.is_empty() { "12h".into() } else { self.desde.clone() }))
    }

    pub fn de(&self, id: &str) -> Option<&Amigo> {
        self.lista.iter().find(|a| a.id == id)
    }

    // ---------------------------------------------------------------- cifrado

    fn cerrar(&self, para: &str, clave: Option<&str>, m: Mensaje) -> Result<Carta> {
        let mia = self.secreta().context("Falta tu ID")?;
        let publica = PublicKey::from(&mia);
        let mut b = vec![1, clave.is_some() as u8];
        b.extend(publica.as_bytes());
        let llave = match clave {
            Some(c) => compartida(&mia, &decodificar_clave(c)?)?,
            // Todavía no se sabe su clave, solo su ID: esto lo pueden leer los que lo tengan.
            None => resumen(&[b"umajukebox hola 1", para.as_bytes()]),
        };
        let suelto: [u8; 24] = rand::random();
        let claro = serde_json::to_vec(&Sobre { cuando: ahora(), n: rand::random(), m })?;
        let datos = [b.as_slice(), para.as_bytes()].concat();
        let c = XChaCha20Poly1305::new(&llave.into()).encrypt(XNonce::from_slice(&suelto), Payload { msg: &claro, aad: &datos }).map_err(|_| anyhow::anyhow!("No he podido cifrar el mensaje"))?;
        b.extend(suelto);
        b.extend(c);
        Ok((buzon(para), B64.encode(b)))
    }

    /// Quién lo manda, con su clave, y qué dice.
    fn abrir(&self, texto: &str) -> Option<(String, String, Sobre)> {
        let b = B64.decode(texto).ok()?;
        let (cabeza, resto) = b.split_at_checked(34)?;
        let (suelto, c) = resto.split_at_checked(24)?;
        let publica: [u8; 32] = cabeza[2..].try_into().ok()?;
        let yo = self.id();
        let llave = match cabeza[..2] {
            [1, 0] => resumen(&[b"umajukebox hola 1", yo.as_bytes()]),
            [1, 1] => compartida(&self.secreta()?, &publica).ok()?,
            _ => return None,
        };
        let datos = [cabeza, yo.as_bytes()].concat();
        let claro = XChaCha20Poly1305::new(&llave.into()).decrypt(XNonce::from_slice(suelto), Payload { msg: c, aad: &datos }).ok()?;
        let s: Sobre = serde_json::from_slice(&claro).ok()?;
        // Con el sobre que puede leer cualquiera que tenga el ID solo se saluda.
        (cabeza[1] == 1 || matches!(s.m, Mensaje::Hola { .. })).then_some(())?;
        Some((id_de(&publica), B64.encode(publica), s))
    }

    // ---------------------------------------------------------------- lo que hace la persona

    pub fn pedir(&mut self, id: &str) -> Result<Vec<Carta>> {
        let id = leer_id(id).context("Ese ID no está bien: son 16 letras y números")?;
        ensure!(id != self.id(), "Ese es tu propio ID");
        match self.lista.iter().position(|a| a.id == id) {
            Some(i) if self.lista[i].estado == Estado::MeLoPide => return self.aceptar(&id),
            Some(i) if self.lista[i].estado == Estado::Amigo => bail!("Ya sois amigos"),
            Some(i) => self.lista[i].pedido = ahora(),
            None => self.lista.push(Amigo { id: id.clone(), nombre: String::new(), estado: Estado::Pedido, clave: None, pedido: ahora() }),
        }
        Ok(vec![self.cerrar(&id, None, Mensaje::Hola { nombre: self.nombre.clone() })?])
    }

    pub fn aceptar(&mut self, id: &str) -> Result<Vec<Carta>> {
        let nombre = self.nombre.clone();
        let a = self.lista.iter_mut().find(|a| a.id == id && a.clave.is_some()).context("Esa petición ya no está")?;
        a.estado = Estado::Amigo;
        let clave = a.clave.clone();
        Ok(vec![self.cerrar(id, clave.as_deref(), Mensaje::Acepta { nombre })?])
    }

    pub fn quitar(&mut self, id: &str) -> Vec<Carta> {
        let Some(i) = self.lista.iter().position(|a| a.id == id) else { return vec![] };
        let a = self.lista.remove(i);
        self.recibidas.retain(|r| r.de != id);
        // A quien se rechaza no se le dice nada.
        if a.estado == Estado::Amigo { self.cerrar(id, a.clave.as_deref(), Mensaje::Adios).into_iter().collect() } else { vec![] }
    }

    /// Los que aún no han contestado puede que no abrieran la app a tiempo: se les pide otra vez.
    pub fn insistir(&mut self) -> Vec<Carta> {
        let viejos: Vec<String> = self.lista.iter().filter(|a| a.estado == Estado::Pedido && ahora() > a.pedido + 11 * 3600).map(|a| a.id.clone()).collect();
        viejos.iter().filter_map(|id| self.pedir(id).ok()).flatten().collect()
    }

    pub fn mandar_cancion(&self, id: &str, c: &Cancion) -> Option<Carta> {
        let a = self.de(id).filter(|a| a.estado == Estado::Amigo)?;
        self.cerrar(id, a.clave.as_deref(), Mensaje::Cancion(Compartida::nueva(c)?)).ok()
    }

    /// Los mensajes, y cuántas canciones van: los archivos del PC se quedan aquí.
    pub fn mandar_playlist(&self, id: &str, p: &Playlist) -> Result<(Vec<Carta>, usize)> {
        let a = self.de(id).filter(|a| a.estado == Estado::Amigo).context("Todavía no sois amigos")?;
        let l: Vec<Compartida> = p.canciones.iter().filter_map(Compartida::nueva).take(CANCIONES).collect();
        ensure!(!l.is_empty(), "Esa playlist solo tiene archivos de tu PC, y tu amigo no los tiene");
        let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::best());
        z.write_all(&serde_json::to_vec(&(limpio(&p.nombre, 80), &l))?)?;
        let b = z.finish()?;
        let trozos: Vec<_> = b.chunks(TROZO).collect();
        ensure!(trozos.len() <= TROZOS, "Esa playlist es demasiado larga para mandarla");
        let lote = rand::random();
        let cartas = trozos.iter().enumerate().map(|(parte, t)| self.cerrar(id, a.clave.as_deref(), Mensaje::Lista { lote, parte, de: trozos.len(), datos: B64.encode(t) }));
        Ok((cartas.collect::<Result<_>>()?, l.len()))
    }

    // ---------------------------------------------------------------- lo que llega

    /// Atiende un mensaje del buzón: qué contar y qué contestar.
    pub fn recibir(&mut self, id_mensaje: &str, texto: &str) -> (Option<Novedad>, Vec<Carta>) {
        self.desde = id_mensaje.chars().filter(|c| c.is_ascii_alphanumeric()).take(40).collect();
        let nada = (None, vec![]);
        let Some((de, clave, s)) = self.abrir(texto) else { return nada };
        if ahora() > s.cuando + CADUCA || s.cuando > ahora() + 3600 * 24 || self.vistos.contains(&s.n) {
            return nada;
        }
        self.vistos.push(s.n);
        if self.vistos.len() > 1000 {
            self.vistos.drain(..500);
        }
        let i = self.lista.iter().position(|a| a.id == de);
        let estado = i.map(|i| self.lista[i].estado);
        match s.m {
            Mensaje::Hola { nombre } => {
                let nombre = Some(limpio(&nombre, 30)).filter(|n| !n.is_empty()).unwrap_or_else(|| bonito(&de));
                match i {
                    None if self.lista.iter().filter(|a| a.estado == Estado::MeLoPide).count() >= 20 => nada,
                    None => {
                        self.lista.push(Amigo { id: de, nombre: nombre.clone(), estado: Estado::MeLoPide, clave: Some(clave), pedido: 0 });
                        (Some(Novedad::Pide(nombre)), vec![])
                    }
                    Some(i) => {
                        (self.lista[i].nombre, self.lista[i].clave) = (nombre.clone(), Some(clave));
                        if estado == Some(Estado::MeLoPide) {
                            return nada;
                        }
                        // Nos lo hemos pedido los dos, o no le llegó mi respuesta.
                        let cartas = self.aceptar(&de).unwrap_or_default();
                        ((estado == Some(Estado::Pedido)).then_some(Novedad::YaAmigos(nombre)), cartas)
                    }
                }
            }
            Mensaje::Acepta { nombre } if estado == Some(Estado::Pedido) => {
                let a = &mut self.lista[i.unwrap()];
                a.nombre = Some(limpio(&nombre, 30)).filter(|n| !n.is_empty()).unwrap_or_else(|| bonito(&de));
                (a.estado, a.clave) = (Estado::Amigo, Some(clave));
                (Some(Novedad::YaAmigos(a.nombre.clone())), vec![])
            }
            _ if estado != Some(Estado::Amigo) => nada,
            Mensaje::Adios => {
                self.lista.remove(i.unwrap());
                nada
            }
            Mensaje::Cancion(c) => {
                // Una petición es para ahora, no para mañana.
                let fresca = ahora() < s.cuando + 900;
                (c.sanear().filter(|_| fresca).map(|cancion| Novedad::Cancion { de, cancion }), vec![])
            }
            Mensaje::Lista { lote, parte, de: n, datos } => {
                let nombre = self.juntar(&de, lote, parte, n, datos);
                (nombre.map(|nombre| Novedad::Playlist { de, nombre }), vec![])
            }
            Mensaje::Acepta { .. } => nada,
        }
    }

    fn juntar(&mut self, de: &str, lote: u64, parte: usize, n: usize, datos: String) -> Option<String> {
        if n == 0 || n > TROZOS || parte >= n {
            return None;
        }
        let i = self.a_medias.iter().position(|x| x.de == de && x.lote == lote).unwrap_or_else(|| {
            if self.a_medias.len() >= 8 {
                self.a_medias.remove(0);
            }
            self.a_medias.push(AMedias { de: de.into(), lote, trozos: vec![None; n] });
            self.a_medias.len() - 1
        });
        *self.a_medias[i].trozos.get_mut(parte)? = Some(datos);
        if self.a_medias[i].trozos.iter().any(|t| t.is_none()) {
            return None;
        }
        let b: Vec<u8> = self.a_medias.remove(i).trozos.into_iter().flatten().filter_map(|t| B64.decode(t).ok()).flatten().collect();
        let mut claro = vec![];
        flate2::read::ZlibDecoder::new(&b[..]).take(4 << 20).read_to_end(&mut claro).ok()?;
        let (nombre, l): (String, Vec<Compartida>) = serde_json::from_slice(&claro).ok()?;
        let canciones: Vec<_> = l.into_iter().take(CANCIONES).filter_map(Compartida::sanear).collect();
        let nombre = Some(limpio(&nombre, 80)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Playlist".into());
        if canciones.is_empty() {
            return None;
        }
        if self.recibidas.len() >= 20 {
            self.recibidas.remove(0);
        }
        self.recibidas.push(Recibida { de: de.into(), canciones, nombre: nombre.clone() });
        Some(nombre)
    }
}

fn decodificar_clave(c: &str) -> Result<[u8; 32]> {
    B64.decode(c).ok().and_then(|b| b.try_into().ok()).context("Falta la clave de tu amigo")
}

fn compartida(mia: &StaticSecret, suya: &[u8; 32]) -> Result<[u8; 32]> {
    let comun = mia.diffie_hellman(&PublicKey::from(*suya));
    ensure!(comun.was_contributory(), "Falta la clave de tu amigo");
    let (a, b) = (*PublicKey::from(mia).as_bytes(), *suya);
    let (a, b) = if a < b { (a, b) } else { (b, a) };
    Ok(resumen(&[b"umajukebox amigos 1", comun.as_bytes(), &a, &b]))
}

// -------------------------------------------------------------------- la red

/// Los manda uno detrás de otro, esperando si el servicio pide calma.
pub fn mandar(cartas: Vec<Carta>) -> Result<()> {
    for (buzon, texto) in cartas {
        for intento in 0.. {
            let r = WEB.post(format!("{SERVIDOR}/{buzon}")).header("Firebase", "no").send(&texto).context("No he podido mandar el mensaje a tu amigo")?;
            match r.status().as_u16() {
                200 => break,
                429 if intento < 5 => std::thread::sleep(Duration::from_secs(6)),
                429 => bail!("Hoy ya se han mandado demasiados mensajes: prueba mañana"),
                n => bail!("No he podido mandar el mensaje a tu amigo ({n})"),
            }
        }
    }
    Ok(())
}

/// Escucha el buzón hasta que `turno` cambie. Llama a `llega` con el número y el texto de cada mensaje.
pub fn escuchar(buzon: String, desde: String, turno: Arc<AtomicU64>, llega: impl Fn(String, String) + Send + 'static) {
    /// Como WEB, pero la respuesta no se acaba nunca: se corta cada cuatro minutos y se vuelve a pedir.
    static LARGA: LazyLock<ureq::Agent> = LazyLock::new(|| {
        let c = WEB.config().clone();
        let tls = c.tls_config().clone();
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_recv_body(Some(Duration::from_secs(240)))
            .http_status_as_error(false)
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
            .tls_config(tls)
            .build()
            .into()
    });
    #[derive(Deserialize)]
    struct Linea {
        id: String,
        event: String,
        #[serde(default)]
        message: String,
    }
    let mio = turno.load(Ordering::Relaxed);
    std::thread::spawn(move || {
        let (mut desde, mut espera) = (desde, 5);
        while turno.load(Ordering::Relaxed) == mio {
            let r = LARGA.get(format!("{SERVIDOR}/{buzon}/json?since={desde}")).call();
            let Some(mut r) = r.ok().filter(|r| r.status().is_success()) else {
                std::thread::sleep(Duration::from_secs(espera));
                espera = (espera * 2).min(300);
                continue;
            };
            espera = 5;
            let lector = BufReader::new(r.body_mut().as_reader().take(50 << 20));
            for l in lector.lines() {
                let Ok(l) = l else { break };
                if turno.load(Ordering::Relaxed) != mio {
                    return;
                }
                if let Ok(l) = serde_json::from_str::<Linea>(&l)
                    && l.event == "message"
                {
                    desde = l.id.clone();
                    llega(l.id, l.message);
                }
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn persona(n: &str) -> Amigos {
        let mut a = Amigos::default();
        a.empezar(n);
        a
    }

    fn echar(a: &mut Amigos, cartas: Vec<Carta>) -> (Vec<Novedad>, Vec<Carta>) {
        let (mut n, mut c) = (vec![], vec![]);
        for (b, t) in cartas {
            assert_eq!(b, a.buzon().unwrap().0);
            assert!(t.len() <= 4096, "{}", t.len());
            let (x, y) = a.recibir("abc", &t);
            n.extend(x);
            c.extend(y);
        }
        (n, c)
    }

    fn yt(n: usize) -> Cancion {
        Cancion { fuente: Fuente::YouTube(format!("video{n:06}")), titulo: format!("Canción número {n}"), artista: format!("Artista {}", n * 7919 % 1000), album: String::new(), duracion: 200.0, portada: Some(format!("https://i.ytimg.com/vi/video{n:06}/hq.jpg")), de: None }
    }

    #[test]
    fn de_no_conocerse_a_compartir() {
        let (mut ana, mut leo, mut eva) = (persona("Ana"), persona("Leo"), persona("Eva"));
        let hola = ana.pedir(&bonito(&leo.id()).to_lowercase()).unwrap();
        let (n, c) = echar(&mut leo, hola.clone());
        assert_eq!((n, c.len()), (vec![Novedad::Pide("Ana".into())], 0));
        assert!(leo.mandar_cancion(&ana.id(), &yt(1)).is_none(), "aún no son amigos");
        let (n, _) = {
            let si = leo.aceptar(&ana.id()).unwrap();
            echar(&mut ana, si)
        };
        assert_eq!(n, [Novedad::YaAmigos("Leo".into())]);
        // Una canción, y la misma carta otra vez.
        let c = ana.mandar_cancion(&leo.id(), &yt(1)).unwrap();
        assert!(eva.recibir("x", &c.1).0.is_none() && eva.abrir(&c.1).is_none(), "no es para Eva");
        assert_eq!(echar(&mut leo, vec![c.clone()]).0.len(), 1);
        assert_eq!(echar(&mut leo, vec![c]).0.len(), 0);
        // Una playlist larga, con los trozos desordenados y un archivo del PC, que no va.
        let mut l: Vec<_> = (0..300).map(yt).collect();
        l.push(Cancion { fuente: Fuente::Archivo("C:/secreto/mia.mp3".into()), portada: None, ..yt(0) });
        let (mut cartas, cuantas) = ana.mandar_playlist(&leo.id(), &Playlist { nombre: "Para correr".into(), canciones: l, ..Default::default() }).unwrap();
        assert_eq!(cuantas, 300);
        cartas.reverse();
        assert_eq!(echar(&mut leo, cartas).0.len(), 1);
        assert_eq!((leo.recibidas[0].canciones.len(), leo.recibidas[0].canciones[7].cancion()), (300, Some(yt(7))));
        // Quien no es amigo no puede mandar nada, aunque sepa el ID.
        eva.pedir(&leo.id()).unwrap();
        let falsa = eva.cerrar(&leo.id(), Some(&B64.encode(PublicKey::from(&leo.secreta().unwrap()).as_bytes())), Mensaje::Cancion(Compartida::nueva(&yt(2)).unwrap())).unwrap();
        assert_eq!(echar(&mut leo, vec![falsa]).0.len(), 0);
        let adios = ana.quitar(&leo.id());
        echar(&mut leo, adios);
        assert!(leo.lista.is_empty() && ana.lista.is_empty());
    }

    #[test]
    fn se_lo_piden_los_dos() {
        let (mut a, mut b) = (persona("A"), persona("B"));
        let (x, y) = (a.pedir(&b.id()).unwrap(), b.pedir(&a.id()).unwrap());
        let (n, r) = echar(&mut b, x);
        assert_eq!(n.len(), 1);
        echar(&mut a, y);
        echar(&mut a, r);
        assert!(a.lista[0].estado == Estado::Amigo && b.lista[0].estado == Estado::Amigo);
    }

    #[test]
    fn no_se_acepta_cualquier_cosa() {
        let mala = |tipo: &str, id: &str, portada: &str| Compartida { tipo: tipo.into(), id: id.into(), titulo: "x\u{202e}\n".into(), artista: String::new(), duracion: f32::NAN, portada: Some(portada.into()) }.sanear();
        assert!(mala("yt", "../../etc/x", "").is_none() && mala("sp", "spotify:album:1", "").is_none() && mala("juego", "../1001", "").is_none() && mala("archivo", "C:/x", "").is_none());
        let c = mala("yt", "abcdefghijk", "https://i.ytimg.com.malo.com/a").unwrap();
        assert_eq!((c.titulo.as_str(), c.duracion, c.portada), ("x", 0.0, None));
        assert!(mala("yt", "abcdefghijk", "https://lh3.googleusercontent.com/a").unwrap().portada.is_some());
        assert_eq!(leer_id("abcd-efgh-jkmn-pqro"), Some("ABCDEFGHJKMNPQR0".into()));
        assert!(leer_id("abcd").is_none() && leer_id("ñbcd-efgh-jkmn-pqr").is_none());
    }
}
