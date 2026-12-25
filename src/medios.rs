//! Lo que suena en cualquier programa (Spotify, el navegador, VLC...) según Windows:
//! los mismos datos y controles que salen al subir el volumen con las teclas.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
use windows::{
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Sesion, GlobalSystemMediaTransportControlsSessionManager as Gestor,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Estado,
    },
    Storage::Streams::{Buffer, DataReader, InputStreamOptions},
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Externo {
    pub app: String,
    pub titulo: String,
    pub artista: String,
    pub album: String,
    pub sonando: bool,
    pub segundo: f32,
    pub duracion: f32,
    pub portada: Option<(u64, Arc<Vec<u8>>)>,
}

pub enum Mando {
    Alternar,
    Siguiente,
    Anterior,
    Ir(f32),
}

/// El identificador que da Windows no está pensado para leerse.
pub fn nombre_app(id: &str) -> String {
    let bajo = id.to_lowercase();
    for (clave, nombre) in [
        ("spotify", "Spotify"),
        ("chrome", "Chrome"),
        ("msedge", "Edge"),
        ("firefox", "Firefox"),
        ("308046b0af4a39cb", "Firefox"),
        ("opera", "Opera"),
        ("brave", "Brave"),
        ("vlc", "VLC"),
        ("zunemusic", "Reproductor multimedia"),
        ("applemusic", "Apple Music"),
        ("itunes", "iTunes"),
        ("tidal", "TIDAL"),
        ("deezer", "Deezer"),
    ] {
        if bajo.contains(clave) {
            return nombre.into();
        }
    }
    let corto = id.rsplit(['!', '\\', '/']).next().unwrap_or(id);
    corto.trim_end_matches(".exe").trim_end_matches(".EXE").to_owned()
}

/// Si está abierta nuestra ventana de YouTube Music, que Windows ve como un programa más.
pub static VENTANA_PROPIA: AtomicBool = AtomicBool::new(false);

fn propia(id: &str) -> bool {
    let id = id.to_lowercase();
    id.contains("umajukebox") || id.contains("msedgewebview2") && VENTANA_PROPIA.load(Ordering::Relaxed)
}

fn elegir(g: &Gestor) -> Option<Sesion> {
    let sesiones: Vec<Sesion> = g
        .GetSessions()
        .ok()?
        .into_iter()
        .filter(|s| s.SourceAppUserModelId().is_ok_and(|i| !propia(&i.to_string())))
        .collect();
    let suena = |s: &Sesion| s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|e| e == Estado::Playing);
    let actual = g.GetCurrentSession().ok().and_then(|s| s.SourceAppUserModelId().ok());
    let es_actual = |s: &Sesion| actual.is_some() && s.SourceAppUserModelId().ok() == actual;
    sesiones.iter().max_by_key(|s| (suena(s), es_actual(s))).cloned()
}

fn leer_portada(s: &windows::Storage::Streams::IRandomAccessStreamReference) -> windows::core::Result<Vec<u8>> {
    let flujo = s.OpenReadAsync()?.join()?;
    let n = flujo.Size()?.min(10 << 20) as u32;
    let b = flujo.ReadAsync(&Buffer::Create(n)?, n, InputStreamOptions::None)?.join()?;
    let mut v = vec![0; b.Length()? as usize];
    DataReader::FromBuffer(&b)?.ReadBytes(&mut v)?;
    Ok(v)
}

fn leer(s: &Sesion, anterior: Option<&Externo>) -> windows::core::Result<Externo> {
    let p = s.TryGetMediaPropertiesAsync()?.join()?;
    let mut e = Externo {
        app: nombre_app(&s.SourceAppUserModelId()?.to_string()),
        titulo: p.Title()?.to_string(),
        artista: p.Artist()?.to_string(),
        album: p.AlbumTitle()?.to_string(),
        sonando: s.GetPlaybackInfo()?.PlaybackStatus()? == Estado::Playing,
        ..Default::default()
    };
    if let Ok(t) = s.GetTimelineProperties() {
        let seg = |d: windows::Foundation::TimeSpan| d.Duration as f32 / 1e7;
        e.duracion = t.EndTime().map(seg).unwrap_or(0.0);
        e.segundo = t.Position().map(seg).unwrap_or(0.0);
        // Windows solo apunta la posición de vez en cuando: se le suma lo pasado desde entonces.
        if e.sonando && let Ok(u) = t.LastUpdatedTime() && u.UniversalTime > 0 {
            let ahora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            let desde_1601 = ahora.as_secs_f64() + 11_644_473_600.0;
            let pasado = desde_1601 - u.UniversalTime as f64 / 1e7;
            if (0.0..36_000.0).contains(&pasado) {
                e.segundo = (e.segundo + pasado as f32).min(e.duracion);
            }
        }
    }
    let igual = anterior.filter(|a| a.titulo == e.titulo && a.artista == e.artista && a.app == e.app && a.portada.is_some());
    e.portada = match igual {
        Some(a) => a.portada.clone(),
        None => p.Thumbnail().and_then(|t| leer_portada(&t)).ok().filter(|v| !v.is_empty()).map(|v| {
            let mut h = DefaultHasher::new();
            v.hash(&mut h);
            (h.finish(), Arc::new(v))
        }),
    };
    Ok(e)
}

/// Un hilo que mira qué suena y obedece a los mandos.
pub fn vigilar(ctx: egui::Context) -> (mpsc::Receiver<Option<Externo>>, mpsc::Sender<Mando>) {
    let (avisos, recibe) = mpsc::channel();
    let (manda, mandos) = mpsc::channel::<Mando>();
    std::thread::spawn(move || {
        let Ok(gestor) = Gestor::RequestAsync().and_then(|o| o.join()) else { return };
        let mut antes: Option<Externo> = None;
        loop {
            let sesion = elegir(&gestor);
            let ahora = sesion.as_ref().and_then(|s| leer(s, antes.as_ref()).ok()).filter(|e| !e.titulo.is_empty());
            if ahora != antes {
                antes = ahora.clone();
                if avisos.send(ahora).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
            match mandos.recv_timeout(Duration::from_millis(600)) {
                Ok(m) => {
                    if let Some(s) = sesion {
                        let _ = match m {
                            Mando::Alternar => s.TryTogglePlayPauseAsync(),
                            Mando::Siguiente => s.TrySkipNextAsync(),
                            Mando::Anterior => s.TrySkipPreviousAsync(),
                            Mando::Ir(t) => s.TryChangePlaybackPositionAsync((t as f64 * 1e7) as i64),
                        }
                        .and_then(|o| o.join());
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    (recibe, manda)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn nombres() {
        assert_eq!(nombre_app("Spotify.exe"), "Spotify");
        assert_eq!(nombre_app("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), "Spotify");
        assert_eq!(nombre_app(r"C:\x\Foobar2000.exe"), "Foobar2000");
        assert!(propia("Umajukebox.exe"));
    }
}
