//! La música del ordenador: buscar archivos en una carpeta y reproducirlos.

use crate::cancion::{Cancion, Fuente};
use anyhow::{Context, Result};
use lofty::{file::{AudioFile, TaggedFileExt}, tag::Accessor};
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub const EXTENSIONES: [&str; 8] = ["mp3", "flac", "ogg", "wav", "m4a", "mp4", "aac", "oga"];

pub fn leer(ruta: &Path) -> Cancion {
    let mut c = Cancion {
        fuente: Fuente::Archivo(ruta.into()),
        titulo: ruta.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        artista: String::new(),
        album: String::new(),
        duracion: 0.0,
        portada: Some(format!("archivo:{}", ruta.display())),
        de: None,
    };
    if let Ok(f) = lofty::read_from_path(ruta) {
        c.duracion = f.properties().duration().as_secs_f32();
        if let Some(t) = f.primary_tag().or(f.first_tag()) {
            let limpio = |s: Option<std::borrow::Cow<str>>| s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
            c.titulo = limpio(t.title()).unwrap_or(c.titulo);
            c.artista = limpio(t.artist()).unwrap_or_default();
            c.album = limpio(t.album()).unwrap_or_default();
        }
    }
    c
}

pub fn es_audio(p: &Path) -> bool {
    p.extension().is_some_and(|e| EXTENSIONES.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Recorre la carpeta y va mandando lo que encuentra.
pub fn recorrer(carpeta: PathBuf, mut mandar: impl FnMut(Vec<Cancion>) -> bool) {
    let mut pendientes = vec![carpeta];
    let mut tanda = vec![];
    while let Some(d) = pendientes.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            // file_type no sigue enlaces: así no se entra en bucles.
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                pendientes.push(e.path());
            } else if t.is_file() && es_audio(&e.path()) {
                tanda.push(leer(&e.path()));
                if tanda.len() >= 40 && !mandar(std::mem::take(&mut tanda)) {
                    return;
                }
            }
        }
    }
    mandar(tanda);
}

/// La carátula de dentro del archivo o, si no tiene, la imagen de su carpeta.
pub fn portada(ruta: &Path) -> Result<Vec<u8>> {
    if let Ok(f) = lofty::read_from_path(ruta)
        && let Some(p) = f.tags().iter().find_map(|t| t.pictures().first())
    {
        return Ok(p.data().to_vec());
    }
    let d = ruta.parent().context("sin carpeta")?;
    ["cover.jpg", "folder.jpg", "cover.png", "front.jpg", "folder.png"]
        .iter()
        .find_map(|n| std::fs::read(d.join(n)).ok())
        .context("sin carátula")
}

pub struct Altavoz {
    _salida: MixerDeviceSink,
    reproductor: Player,
}

impl Altavoz {
    pub fn nuevo() -> Result<Self> {
        let mut salida = DeviceSinkBuilder::open_default_sink().context("No encuentro ningún altavoz")?;
        salida.log_on_drop(false);
        Ok(Self { reproductor: Player::connect_new(salida.mixer()), _salida: salida })
    }

    pub fn poner(&self, ruta: &Path) -> Result<()> {
        let f = std::fs::File::open(ruta).with_context(|| format!("No puedo abrir {}", ruta.display()))?;
        let d = Decoder::try_from(f).with_context(|| format!("No sé reproducir {}", ruta.display()))?;
        self.reproductor.clear();
        self.reproductor.append(d);
        self.reproductor.play();
        Ok(())
    }

    /// Una del juego, ya abierta. Si `en_pausa`, se queda esperando.
    pub fn poner_del_juego(&self, m: crate::hca::Musica, en_pausa: bool) {
        self.reproductor.clear();
        self.reproductor.append(m);
        self.pausa(en_pausa);
    }

    pub fn pausa(&self, si: bool) {
        if si { self.reproductor.pause() } else { self.reproductor.play() }
    }

    pub fn parar(&self) {
        self.reproductor.clear();
    }

    pub fn ir(&self, s: f32) {
        let _ = self.reproductor.try_seek(Duration::from_secs_f32(s.max(0.0)));
    }

    pub fn volumen(&self, v: f32) {
        // El oído no es lineal: así la mitad del mando suena a la mitad.
        self.reproductor.set_volume(v * v);
    }

    pub fn segundo(&self) -> f32 {
        self.reproductor.get_pos().as_secs_f32()
    }

    pub fn terminado(&self) -> bool {
        self.reproductor.empty()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use rodio::Source;

    /// Cada canción de la caja tiene su audio, suena y se puede saltar dentro de ella.
    #[test]
    #[ignore = "necesita modelos/musica"]
    fn canciones_del_juego() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("modelos");
        for juego in ["global", "jp"] {
            let datos: serde_json::Value = serde_json::from_slice(&std::fs::read(base.join(juego).join("jukebox/datos.json")).unwrap()).unwrap();
            let l = datos["canciones"].as_array().unwrap();
            for c in l {
                let ruta = base.join(format!("musica/{}.ogg", c["id"]));
                let largo = leer(&ruta).duracion;
                assert!(largo > 15.0, "{}: {largo} s", ruta.display());
                let mut d = Decoder::try_from(std::fs::File::open(&ruta).unwrap()).unwrap();
                d.try_seek(Duration::from_secs_f32(largo * 0.5)).unwrap();
                let pico = d.take(48000 * 2).fold(0f32, |a, x| a.max(x.abs()));
                assert!(pico > 0.02 && pico < 1.3, "{}: pico {pico}", ruta.display());
            }
            println!("{juego}: {} canciones", l.len());
        }
    }
}
