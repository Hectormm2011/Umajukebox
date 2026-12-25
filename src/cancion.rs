//! Una canción, venga de donde venga, y lo que se guarda entre sesiones.

use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Fuente {
    Archivo(PathBuf),
    YouTube(String),
    Spotify(String),
    /// Lo que esté sonando en otro programa: se ve y se controla, pero no se elige.
    Externa(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cancion {
    pub fuente: Fuente,
    pub titulo: String,
    pub artista: String,
    #[serde(default)]
    pub album: String,
    /// Segundos; 0 si no se sabe.
    #[serde(default)]
    pub duracion: f32,
    /// Dirección web de la carátula, `archivo:<ruta>` o `memoria:<clave>`.
    #[serde(default)]
    pub portada: Option<String>,
    /// El amigo que la ha pedido. Va con ella a la cola y al historial, pero no a las playlists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub de: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Anotada {
    pub cancion: Cancion,
    #[serde(default)]
    pub veces: u32,
    #[serde(default)]
    pub umazed: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Likes {
    pub video: String,
    pub cuantos: u64,
    /// Segundos desde 1970: pasado un día se vuelven a mirar.
    pub cuando: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Idioma {
    Espanol,
    Ingles,
    Japones,
}

impl Idioma {
    /// El de Windows; si no es ninguno de los tres, inglés.
    pub fn de_windows() -> Self {
        match unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3ff {
            0x0a => Self::Espanol,
            0x11 => Self::Japones,
            _ => Self::Ingles,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Playlist {
    pub nombre: String,
    /// De dónde salió: `yt:<lista>` o `sp:<lista>`. Vacío en las hechas aquí.
    pub de: String,
    pub canciones: Vec<Cancion>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Guardado {
    pub idioma: Idioma,
    pub volumen: f32,
    /// "global" o "jp": de qué juego salen los personajes y sus comentarios.
    pub juego: String,
    /// `None`: baila una distinta en cada canción.
    pub personaje: Option<u32>,
    /// El traje elegido para cada personaje; vacío es el uniforme.
    pub trajes: HashMap<u32, String>,
    /// Los que no tienen uno elegido salen con el suyo en vez de con el uniforme.
    pub cada_una_con_el_suyo: bool,
    /// Los modelos de cuerpo entero en vez de los chibis.
    pub modelo_normal: bool,
    /// `None`: va cambiando solo.
    pub baile: Option<String>,
    pub en_bucle: bool,
    /// La letra en la pantalla de la caja, en lugar de la carátula.
    pub letra: bool,
    pub letra_romaji: bool,
    pub letra_traducida: bool,
    /// Avisar cuando salga una versión nueva de la app.
    pub buscar_version: bool,
    /// Al vaciarse la cola, poner algo del historial. Con otro nombre en el archivo porque antes venía
    /// encendido sin que nadie lo pidiera.
    #[serde(rename = "seguir_con_el_historial")]
    pub peticiones_ajenas: bool,
    pub escuchar_otros: bool,
    pub carpeta_musica: Option<PathBuf>,
    pub spotify_id: String,
    /// La más reciente, la última.
    pub historial: Vec<Anotada>,
    pub cola: Vec<Cancion>,
    pub playlists: Vec<Playlist>,
    /// Los «me gusta» de YouTube, por canción: ver App::mirar_likes.
    pub likes: HashMap<String, Likes>,
}

impl Default for Guardado {
    fn default() -> Self {
        Self {
            idioma: Idioma::de_windows(),
            volumen: 0.7,
            juego: "global".into(),
            personaje: None,
            trajes: HashMap::new(),
            cada_una_con_el_suyo: false,
            modelo_normal: false,
            baile: None,
            en_bucle: false,
            letra: false,
            letra_romaji: true,
            letra_traducida: true,
            buscar_version: true,
            peticiones_ajenas: false,
            escuchar_otros: true,
            carpeta_musica: None,
            spotify_id: String::new(),
            historial: vec![],
            cola: vec![],
            playlists: vec![],
            likes: HashMap::new(),
        }
    }
}

impl Guardado {
    pub fn leer(ruta: &Path) -> Self {
        let Ok(texto) = std::fs::read_to_string(ruta) else { return Self::default() };
        serde_json::from_str(&texto).unwrap_or_else(|e| {
            // Que un archivo estropeado no se pierda al guardar encima.
            eprintln!("{}: {e}", ruta.display());
            let _ = std::fs::rename(ruta, ruta.with_extension("json.estropeado"));
            Self::default()
        })
    }

    pub fn escribir(&self, ruta: &Path) -> anyhow::Result<()> {
        if let Some(d) = ruta.parent() {
            std::fs::create_dir_all(d)?;
        }
        let nuevo = ruta.with_extension("json.nuevo");
        std::fs::write(&nuevo, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(nuevo, ruta)?;
        Ok(())
    }

    /// Pasa la canción al final del historial y devuelve su ficha.
    pub fn anotar(&mut self, c: &Cancion) -> &mut Anotada {
        let mut a = match self.historial.iter().position(|a| a.cancion.fuente == c.fuente) {
            Some(i) => self.historial.remove(i),
            None => Anotada { cancion: c.clone(), veces: 0, umazed: 0 },
        };
        a.cancion = c.clone();
        a.veces += 1;
        self.historial.push(a);
        if self.historial.len() > 500 {
            self.historial.remove(0);
        }
        self.historial.last_mut().unwrap()
    }
}

pub fn minutos(s: f32) -> String {
    let s = s.max(0.0) as u32;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}
