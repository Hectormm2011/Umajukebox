//! La aplicación: qué suena, qué viene después, quién baila y cómo se ve.

mod letra;
mod panel_amigos;
mod panel_extensiones;
mod panel_mods;
mod pantalla;
mod pedir;
mod playlists;

use crate::{
    amigos::Amigos,
    cancion::{Anotada, Cancion, Fuente, Guardado, Idioma, Likes},
    imagenes::Imagenes,
    letrero::{Rotulista, letras_de_egui},
    extensiones::Extension,
    locales::{self, Altavoz},
    medios::{self, Externo, Mando},
    modelo::{Capa, Modelo},
    mods::Mod,
    novedades,
    motor::Motor,
    reproductor::{Aviso, Orden},
    spotify::{self, Spotify},
    youtube::{self, VentanaYt},
};
use anyhow::Result;
use egui::Color32;
use glam::Mat4;
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
};

#[derive(Deserialize)]
struct Personaje {
    id: u32,
    nombre: String,
    #[serde(default)]
    nombre_en: String,
    #[serde(default)]
    nombre_jp: String,
    #[serde(default)]
    color: String,
    comentarios: Vec<String>,
    #[serde(default)]
    comentarios_en: Vec<String>,
    #[serde(default)]
    comentarios_jp: Vec<String>,
    /// Los no jugables: en el juego solo existen a tamaño normal.
    #[serde(default)]
    sin_chibi: bool,
    /// Aparte del uniforme, que lo tienen todos.
    #[serde(default)]
    trajes: Vec<Traje>,
}

#[derive(Deserialize)]
struct Traje {
    id: String,
    nombre_en: String,
    nombre_jp: String,
}

/// Una canción de la caja de música del juego.
#[derive(Deserialize)]
struct DelJuego {
    id: u32,
    /// Dónde tiene el juego su música; vacío si aún no la ha descargado.
    #[serde(default)]
    archivo: PathBuf,
    /// Si el juego trae su letra.
    #[serde(default)]
    letra: bool,
    titulo_en: String,
    titulo_jp: String,
    creditos_en: String,
    #[serde(default)]
    creditos_jp: String,
    descripcion_en: String,
    #[serde(default)]
    descripcion_jp: String,
}

#[derive(Deserialize)]
struct Baile {
    nombre: String,
    tipos: Vec<u32>,
}

#[derive(Deserialize)]
struct Datos {
    /// La carpeta de la que salieron, para volver a por los personajes.
    #[serde(default)]
    juego: String,
    personajes: Vec<Personaje>,
    bailes: Vec<Baile>,
    #[serde(default)]
    canciones: Vec<DelJuego>,
}

/// Lo que comparten la app y el dibujo en 3D.
struct Escena {
    motor: Motor,
    chibi_nuevo: Option<Arc<Modelo>>,
    letrero_nuevo: Option<(u32, Vec<u8>)>,
    postura: Option<(Arc<Modelo>, Vec<Mat4>)>,
    /// Lo que ha tardado el 3D del último fotograma, en ms.
    tardado: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Fase {
    Entrada,
    Bucle,
    Salida,
    Quieta,
    /// El de agradecer un Umazing!
    Gesto,
}

/// Qué movimiento toca y la mezcla con el anterior.
struct Danza {
    baile: String,
    fase: Fase,
    desde: f64,
    antes: Option<(String, f64)>,
}

const FUNDIDO: f64 = 0.22;

/// Lo que se encoge un modelo normal para ser tan alto como un chibi.
const ENTRE_CHIBIS: f32 = 0.66;

impl Danza {
    fn clip(&self) -> String {
        match self.fase {
            Fase::Entrada => format!("{}_entrada", self.baile),
            Fase::Bucle => format!("{}_bucle", self.baile),
            Fase::Salida => format!("{}_salida", self.baile),
            Fase::Quieta => "quieta_bucle".into(),
            Fase::Gesto => "umazing_gesto".into(),
        }
    }

    fn cambiar(&mut self, fase: Fase, baile: Option<String>, ahora: f64) {
        self.antes = Some((self.clip(), self.desde));
        self.fase = fase;
        if let Some(b) = baile {
            self.baile = b;
        }
        self.desde = ahora;
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Panel {
    Pedir,
    Historial,
    Menu,
    Personajes,
    Bailes,
    Trajes,
    Mods,
    Extensiones,
    Amigos,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Pestana {
    Juego,
    YouTube,
    Spotify,
    Locales,
    Playlists,
    Cola,
}

#[derive(Default)]
struct Lista {
    canciones: Vec<Cancion>,
    buscando: bool,
    error: Option<String>,
    /// Para no mezclar la respuesta de una búsqueda vieja con la nueva.
    turno: u64,
}

struct Particula {
    letra: &'static str,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    nace: f64,
    vida: f32,
    color: Color32,
    talla: f32,
}

type Cambio = Box<dyn FnOnce(&mut App) + Send>;
type TareaSp = Box<dyn FnOnce(&mut Spotify) -> Option<Cambio> + Send>;

pub struct App {
    letra: letra::DeLaCancion,
    mods: Vec<Mod>,
    nueva: Option<novedades::Nueva>,
    /// Cuánto se ha bajado de ella, si se está bajando.
    bajando: Option<f32>,
    /// Cuándo volver a mirar si hay otra.
    version_a: f64,
    amigos: Amigos,
    /// Cambia al conectarse o desconectarse: lo que escuchaba antes se retira.
    amigos_turno: Arc<std::sync::atomic::AtomicU64>,
    escribiendo: panel_amigos::Escribiendo,
    /// El que se va a borrar si se vuelve a pulsar.
    borrar_mod: Option<PathBuf>,
    despensa: Arc<crate::despensa::Despensa>,
    audios: HashMap<String, PathBuf>,
    /// Desde cuándo se espera al personaje que viene.
    llega: Option<f64>,
    ctx: egui::Context,
    base: PathBuf,
    /// Donde se guarda todo lo de la persona.
    en: PathBuf,
    guardado: Guardado,
    guardar_a: Option<f64>,
    datos: Datos,
    escena: Arc<Mutex<Escena>>,
    rotulista: Rotulista,
    rotulo: String,
    imagenes: Imagenes,
    cambios: mpsc::Receiver<Cambio>,
    mandar_cambio: mpsc::Sender<Cambio>,

    externo: Option<Externo>,
    externo_rx: mpsc::Receiver<Option<Externo>>,
    mandos: mpsc::Sender<Mando>,
    altavoz: Option<Altavoz>,
    yt: Option<VentanaYt>,
    yt_avisos: (mpsc::Sender<Aviso>, mpsc::Receiver<Aviso>),
    yt_visible: bool,
    /// Las opciones de una extensión están abiertas.
    yt_opciones: bool,
    /// Han cambiado las extensiones: con la próxima canción se abre otra vez.
    yt_vieja: bool,
    extensiones: Vec<Extension>,
    extensiones_fuera: Vec<Extension>,
    /// Las que el navegador no ha querido.
    extensiones_mal: HashSet<String>,
    /// El que dice tener la web (0..100); se enseña en las pruebas.
    yt_volumen: f32,
    spotify: mpsc::Sender<TareaSp>,
    sp_conectado: bool,
    sp_listas: Vec<spotify::Lista>,
    sp_visto: bool,
    sp_consulta: f64,
    sp_ocupado: bool,
    /// La lista de Spotify que se está viendo: (nombre, id).
    sp_abierta: Option<(String, String)>,

    /// Cuál de `guardado.playlists` se está viendo.
    playlist: usize,
    trayendo: bool,
    /// Se ha pulsado «Borrar» una vez y falta confirmarlo.
    borrar_seguro: bool,

    actual: Option<Cancion>,
    turno: u64,
    ajena: bool,
    pasadas: Vec<Cancion>,
    /// Las que vuelven a sonar por ir atrás: los amigos ya las recibieron, si les tocaba.
    ya_contadas: Vec<Fuente>,
    segundo: f32,
    duracion: f32,
    pausada: bool,
    cargando: bool,
    anuncio: bool,
    /// El anuncio ya tiene puesto su botón de saltar.
    saltable: bool,
    /// Se sabe dónde está ese botón: se puede enseñar encima de la caja.
    boton_de_yt: bool,
    /// El sitio que se le ha dado, en píxeles de la ventana.
    recuadro: Option<[i32; 4]>,
    /// Ya se ve, y desde cuándo se espera.
    recuadro_puesto: bool,
    recuadro_desde: f64,
    /// El identificador de esta ventana.
    ventana: isize,
    /// La que ya se ha llevado su Umazed! desde que empezó a sonar.
    umazed_a: Option<(Fuente, String)>,
    /// Cuándo se puso la que suena.
    puesta_a: f64,
    /// La última vez que hizo falta la ventana de YouTube Music.
    yt_util: f64,
    /// La imagen que ha puesto el usuario detrás de la caja.
    pared: Option<egui::TextureHandle>,
    /// Si YouTube frena las consultas, hasta cuándo no se le pregunta más.
    likes_a: f64,
    fallos: u32,

    personaje: u32,
    /// El que lleva puesto: ver traje_de.
    traje: String,
    /// Cuántos modelos se han pedido, para quedarse solo con el último.
    vez: u32,
    /// Cómo va la tela del modelo, y de cuándo es.
    vaiven: (f64, crate::tela::Vaiven),
    comentario: String,
    danza: Danza,
    duraciones: HashMap<String, f32>,
    modelo: Option<Arc<Modelo>>,
    encendido: f32,
    color_luz: usize,
    particulas: Vec<Particula>,
    nota: f64,

    panel: Option<Panel>,
    pestana: Pestana,
    /// Cuál está marcada en la ventana de pedir (posición en la lista de su pestaña).
    elegida: usize,
    textos: HashMap<Pestana, String>,
    listas: HashMap<Pestana, Lista>,
    filtro: String,
    enfocar: bool,
    aviso: Option<(String, f64)>,
    guion: Vec<(f64, String)>,
    inicio: f64,
    reloj: std::time::Instant,
    medida: Medida,
    /// Pulsaciones simuladas de las pruebas, una por fotograma.
    toques: std::collections::VecDeque<egui::Event>,
}

/// Cuánto tarda cada fotograma, para las pruebas.
#[derive(Default)]
struct Medida {
    ultimo: Option<std::time::Instant>,
    /// Entre un fotograma y el siguiente, en ms.
    entre: Vec<f32>,
    /// Lo que se trabaja en cada parte, en ms: lógica, interfaz y 3D.
    partes: [Vec<f32>; 3],
}

fn numero(x: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    x.hash(&mut h);
    h.finish()
}

fn color(hex: &str) -> Color32 {
    let n = u32::from_str_radix(hex, 16).unwrap_or(0xEE6FAB);
    Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

fn leer_datos(base: &std::path::Path, juego: &str) -> Result<Datos> {
    Ok(serde_json::from_slice(&std::fs::read(base.join("modelos").join(juego).join("jukebox/datos.json"))?)?)
}

/// La música de las canciones del juego que ya estén descargadas, de cualquiera de las dos versiones.
fn audios(base: &std::path::Path) -> HashMap<String, PathBuf> {
    let todas = ["global", "jp"].iter().filter_map(|j| leer_datos(base, j).ok()).flat_map(|d| d.canciones);
    todas.filter(|c| c.archivo.exists()).map(|c| (c.id.to_string(), c.archivo)).collect()
}

impl App {
    pub fn nueva(cc: &eframe::CreationContext, base: PathBuf, en: Option<PathBuf>, guion: Option<PathBuf>) -> Result<Self> {
        let en = en.unwrap_or_else(|| base.join("datos"));
        let ctx = cc.egui_ctx.clone();
        ctx.set_fonts(letras_de_egui());
        ctx.set_theme(egui::Theme::Light);
        let mut guardado = Guardado::leer(&en.join("umajukebox.json"));
        if leer_datos(&base, &guardado.juego).is_err() {
            guardado.juego = if guardado.juego == "global" { "jp" } else { "global" }.into();
        }
        let mut datos = leer_datos(&base, &guardado.juego)?;
        let gl = cc.gl.as_ref().ok_or_else(|| anyhow::anyhow!("sin OpenGL"))?;
        let cada = crate::motor::ajustar_ritmo();
        if guion.is_some() {
            println!("un fotograma cada {cada} refrescos; gráfica: {}", unsafe { glow::HasContext::get_parameter_string(gl.as_ref(), glow::RENDERER) });
        }
        let motor = Motor::nuevo(gl, &base.join("modelos").join(&guardado.juego).join("jukebox"))?;
        let (externo_rx, mandos) = medios::vigilar(ctx.clone());
        let (mandar_cambio, cambios) = mpsc::channel::<Cambio>();

        let (spotify, tareas) = mpsc::channel::<TareaSp>();
        let (id, resp, c2) = (guardado.spotify_id.clone(), mandar_cambio.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut s = Spotify::nuevo(&id);
            for t in tareas {
                if let Some(c) = t(&mut s) {
                    let _ = resp.send(c);
                    c2.request_repaint();
                }
            }
        });

        let guion = guion.and_then(|g| std::fs::read_to_string(g).ok()).unwrap_or_default();
        let guion = guion
            .lines()
            .filter_map(|l| l.trim().split_once(' '))
            .filter_map(|(t, o)| Some((t.parse().ok()?, o.to_owned())))
            .collect();
        let mods = crate::mods::leer(&en.join("mods"));
        panel_mods::meter(&mut datos, &mods);
        let personaje = guardado
            .personaje
            .filter(|p| datos.personajes.iter().any(|x| x.id == *p))
            .or(datos.personajes.iter().map(|p| p.id).find(|&p| p == 1041))
            .or(datos.personajes.first().map(|p| p.id))
            .ok_or_else(|| anyhow::anyhow!("No hay ningún personaje en modelos/"))?;
        let conectado = !guardado.spotify_id.is_empty() && Spotify::nuevo(&guardado.spotify_id).conectado();
        let baile = datos.bailes.first().map(|b| b.nombre.clone()).unwrap_or_default();
        let datos_canciones = !datos.canciones.is_empty();
        let mut app = Self {
            imagenes: Imagenes::nuevo(ctx.clone(), base.join("modelos")),
            despensa: Arc::new(crate::despensa::Despensa::nueva(&base)),
            audios: audios(&base),
            llega: None,
            letra: Default::default(),
            mods,
            nueva: None,
            bajando: None,
            version_a: 5.0,
            amigos: Amigos::leer(&en.join("amigos.json")),
            amigos_turno: Default::default(),
            escribiendo: Default::default(),
            borrar_mod: None,
            escena: Arc::new(Mutex::new(Escena { motor, chibi_nuevo: None, letrero_nuevo: None, postura: None, tardado: 0.0 })),
            rotulista: Rotulista::nuevo(),
            rotulo: String::new(),
            ctx,
            base,
            en,
            guardado,
            guardar_a: None,
            datos,
            cambios,
            mandar_cambio,
            externo: None,
            externo_rx,
            mandos,
            altavoz: None,
            yt: None,
            yt_avisos: mpsc::channel(),
            yt_visible: false,
            yt_opciones: false,
            yt_vieja: false,
            extensiones: vec![],
            extensiones_fuera: vec![],
            extensiones_mal: HashSet::new(),
            yt_volumen: -1.0,
            spotify,
            sp_conectado: conectado,
            sp_listas: vec![],
            sp_visto: false,
            sp_consulta: 0.0,
            sp_ocupado: false,
            sp_abierta: None,
            playlist: 0,
            trayendo: false,
            borrar_seguro: false,
            actual: None,
            turno: 0,
            ajena: false,
            pasadas: vec![],
            ya_contadas: vec![],
            segundo: 0.0,
            duracion: 0.0,
            pausada: false,
            cargando: false,
            anuncio: false,
            saltable: false,
            boton_de_yt: false,
            recuadro: None,
            recuadro_puesto: false,
            recuadro_desde: 0.0,
            ventana: 0,
            umazed_a: None,
            puesta_a: 0.0,
            yt_util: 0.0,
            pared: None,
            likes_a: 0.0,
            fallos: 0,
            personaje,
            traje: String::new(),
            vez: 0,
            vaiven: Default::default(),
            comentario: String::new(),
            danza: Danza { baile, fase: Fase::Quieta, desde: 0.0, antes: None },
            duraciones: HashMap::new(),
            modelo: None,
            encendido: 0.0,
            color_luz: 5,
            particulas: vec![],
            nota: 0.0,
            panel: None,
            pestana: if datos_canciones { Pestana::Juego } else { Pestana::YouTube },
            elegida: 0,
            textos: HashMap::new(),
            listas: HashMap::new(),
            filtro: String::new(),
            enfocar: false,
            aviso: None,
            guion,
            inicio: 0.0,
            reloj: std::time::Instant::now(),
            medida: Medida::default(),
            toques: Default::default(),
        };
        app.cargar_personaje();
        app.cargar_pared();
        app.titular();
        app.comentar();
        app.conectar_amigos();
        if let Some(c) = app.guardado.carpeta_musica.clone() {
            app.leer_carpeta(c);
        }
        Ok(app)
    }

    /// De lo que viene del juego, lo que se lee en el idioma puesto. El juego no está en español:
    /// ahí se usa el inglés, que trae los nombres en nuestras letras.
    fn del_juego<'a>(&self, ingles: &'a str, japones: &'a str) -> &'a str {
        if self.guardado.idioma == Idioma::Japones && !japones.is_empty() { japones } else { ingles }
    }

    fn nombre<'a>(&self, p: &'a Personaje) -> &'a str {
        let n = self.del_juego(&p.nombre_en, &p.nombre_jp);
        if n.is_empty() { &p.nombre } else { n }
    }

    /// Las canciones del juego guardadas llevan el título del idioma que había al pedirlas: se pone el de ahora.
    fn titular(&mut self) {
        let jp = self.guardado.idioma == Idioma::Japones;
        let titulos: HashMap<String, String> =
            self.datos.canciones.iter().map(|c| (c.id.to_string(), if jp { &c.titulo_jp } else { &c.titulo_en }.clone())).collect();
        let poner = |c: &mut Cancion| {
            if let Some(t) = Self::clave_likes(c).and_then(|k| titulos.get(k.strip_prefix("juego:")?).cloned()) {
                c.titulo = t;
            }
        };
        let g = &mut self.guardado;
        g.historial.iter_mut().for_each(|a| poner(&mut a.cancion));
        g.cola.iter_mut().chain(g.playlists.iter_mut().flat_map(|p| &mut p.canciones)).chain(&mut self.pasadas).for_each(poner);
        if let Some(c) = &mut self.actual {
            let suya = self.umazed_a.as_ref().is_some_and(|(f, t)| *f == c.fuente && *t == c.titulo);
            poner(c);
            if suya {
                self.umazed_a = Some((c.fuente.clone(), c.titulo.clone()));
            }
        }
    }

    fn cambiar_idioma(&mut self, i: Idioma) {
        self.guardado.idioma = i;
        self.titular();
        self.comentar();
        self.cambiado();
    }

    fn t(&self, es: &'static str, en: &'static str) -> &'static str {
        match self.guardado.idioma {
            Idioma::Espanol => es,
            Idioma::Ingles => en,
            Idioma::Japones => crate::idiomas::en_japones(en),
        }
    }

    /// Segundos desde que se abrió. El reloj de egui se para con la ventana minimizada.
    fn ahora(&self) -> f64 {
        self.reloj.elapsed().as_secs_f64()
    }

    fn avisar(&mut self, s: impl Into<String>) {
        let s = crate::idiomas::error(&s.into(), self.guardado.idioma);
        self.aviso = Some((s, self.ahora() + 6.0));
    }

    fn cambiado(&mut self) {
        self.guardar_a = Some(self.ahora() + 1.0);
    }

    fn guardar(&mut self) {
        self.guardar_a = None;
        if let Err(e) = self.guardado.escribir(&self.en.join("umajukebox.json")) {
            self.avisar(format!("No se pudo guardar: {e}"));
        }
    }

    /// `datos/fondo` es una copia de la imagen elegida: así da igual si luego se mueve o se borra.
    fn cargar_pared(&mut self) {
        let copia = self.en.join("fondo");
        if copia.exists() {
            self.aparte(move || crate::imagenes::pared(&copia), |a, r| match r {
                Ok(i) => a.pared = Some(a.ctx.load_texture("pared", i, egui::TextureOptions::LINEAR)),
                Err(e) => eprintln!("fondo: {e:#}"),
            });
        }
    }

    fn poner_pared(&mut self, ruta: PathBuf) {
        let copia = self.en.join("fondo");
        let guardar = move || {
            // Primero se abre: una que no valga no debe llevarse por delante la que había.
            let i = crate::imagenes::pared(&ruta)?;
            if let Some(d) = copia.parent() {
                std::fs::create_dir_all(d)?;
            }
            std::fs::copy(&ruta, &copia)?;
            anyhow::Ok(i)
        };
        self.aparte(guardar, |a, r| match r {
            Ok(i) => a.pared = Some(a.ctx.load_texture("pared", i, egui::TextureOptions::LINEAR)),
            Err(e) => {
                eprintln!("fondo: {e:#}");
                let s = a.t("No he podido abrir esa imagen", "That image couldn't be opened");
                a.avisar(s);
            }
        });
    }

    fn quitar_pared(&mut self) {
        if let Err(e) = std::fs::remove_file(self.en.join("fondo")) {
            eprintln!("fondo: {e}");
        }
        self.pared = None;
    }

    /// Hace algo lento en otro hilo y aplica el resultado cuando llegue.
    fn aparte<T: Send + 'static>(&self, trabajo: impl FnOnce() -> T + Send + 'static, luego: impl FnOnce(&mut App, T) + Send + 'static) {
        let (tx, ctx) = (self.mandar_cambio.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = trabajo();
            let _ = tx.send(Box::new(move |a| luego(a, r)));
            ctx.request_repaint();
        });
    }

    fn con_spotify<T: Send + 'static>(
        &self,
        trabajo: impl FnOnce(&mut Spotify) -> T + Send + 'static,
        luego: impl FnOnce(&mut App, T) + Send + 'static,
    ) {
        let _ = self.spotify.send(Box::new(move |s| {
            let r = trabajo(s);
            Some(Box::new(move |a: &mut App| luego(a, r)))
        }));
    }

    // ---------------------------------------------------------------- versiones nuevas

    /// Al empezar y una vez al día.
    fn mirar_version(&mut self) {
        let ahora = self.ahora();
        if novedades::REPO.is_empty() || !self.guardado.buscar_version || ahora - self.inicio < self.version_a {
            return;
        }
        self.version_a = ahora - self.inicio + 86400.0;
        self.aparte(novedades::mirar, |a, r| match r {
            Ok(Some(n)) if a.nueva.as_ref() != Some(&n) => {
                a.avisar(format!("{} {}", a.t("Hay una versión nueva. Está en el Menú:", "A new version is out. See the Menu:"), n.version));
                a.nueva = Some(n);
            }
            Ok(_) => {}
            Err(e) => eprintln!("versión nueva: {e:#}"),
        });
    }

    fn actualizar(&mut self) {
        let Some(n) = self.nueva.clone().filter(|_| self.bajando.is_none()) else { return };
        if !crate::preparar::hay_extractor(&self.base) {
            return crate::abrir_web(&n.pagina); // no está instalada con el .msi
        }
        self.bajando = Some(0.0);
        let (tx, ctx) = (self.mandar_cambio.clone(), self.ctx.clone());
        let avance = move |k: f32| {
            let _ = tx.send(Box::new(move |a: &mut App| a.bajando = a.bajando.map(|_| k)));
            ctx.request_repaint();
        };
        self.aparte(
            move || novedades::bajar(&n, avance).and_then(|r| novedades::instalar(&r)),
            |a, r| {
                a.bajando = None;
                match r {
                    Ok(()) => a.ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    Err(e) => a.avisar(format!("{e:#}")),
                }
            },
        );
    }

    // ---------------------------------------------------------------- personajes

    fn ficha(&self) -> &Personaje {
        self.datos.personajes.iter().find(|p| p.id == self.personaje).unwrap_or(&self.datos.personajes[0])
    }

    /// El identificador del traje con el que sale; vacío, el uniforme.
    fn traje_de(&self, id: u32) -> String {
        let suyos = self.datos.personajes.iter().find(|p| p.id == id).map_or(&[][..], |p| &p.trajes);
        match self.guardado.trajes.get(&id) {
            Some(t) if t.is_empty() || suyos.iter().any(|x| x.id == *t) => t.clone(),
            _ if self.guardado.cada_una_con_el_suyo => suyos.iter().find(|t| !t.id.starts_with("mod:")).map(|t| t.id.clone()).unwrap_or_default(),
            _ => String::new(),
        }
    }

    fn poner_traje(&mut self, traje: String) {
        self.guardado.trajes.insert(self.personaje, traje);
        self.cambiado();
        self.vestir();
    }

    /// Vuelve a cargar el personaje si le toca otro traje.
    fn vestir(&mut self) {
        if self.traje != self.traje_de(self.personaje) {
            self.cargar_personaje();
        }
    }

    fn cargar_personaje(&mut self) {
        let id = self.personaje;
        let traje = self.traje_de(id);
        self.traje = traje.clone();
        self.vez += 1;
        let vez = self.vez;
        self.llega = Some(self.ahora());
        self.despensa.ultima.store(vez, std::sync::atomic::Ordering::Relaxed);
        let entero = self.guardado.modelo_normal;
        let sin_chibi = self.ficha().sin_chibi;
        // Quien no tiene chibi baila con los movimientos de otro.
        let de_mod = self.mods.iter().find(|m| m.traje() == traje).and_then(|m| m.cuerpo()).map(|(chibi, _, t)| (chibi, t));
        let (mods, propio) = self.con_que_mods(id, &traje);
        let maestro = if sin_chibi { self.datos.personajes.iter().find(|p| !p.sin_chibi).map_or(id, |p| p.id) } else { id };
        let (d, region, juego) = (self.despensa.clone(), self.guardado.juego.clone(), self.datos.juego.clone());
        let cargar = move || {
            let con = |cual: String, mods: &[(String, PathBuf)]| Modelo::cargar(&d.traer_con(&region, &juego, &cual, vez, mods)?);
            let traer = |cual: String| con(cual, &mods);
            let uniforme = if propio.is_some() { con(format!("chibis/{maestro}"), &[]) } else { traer(format!("chibis/{maestro}")) }?;
            if let Some((ruta, escala)) = propio {
                let (mut m, es_chibi) = crate::ajeno::cargar(&ruta, uniforme)?;
                m.escala = escala * if entero || es_chibi { 1.0 } else { ENTRE_CHIBIS };
                return Ok(m);
            }
            // Un cuerpo del juego cambiado, como traje aparte: solo existe en uno de los dos tamaños.
            if let Some((chibi, traje)) = de_mod {
                let mut m = traer(format!("{}/{id}{}", if chibi { "trajes" } else { "normales" }, if sin_chibi { String::new() } else { format!("_{traje}") }))?;
                if chibi { m.bailar_como(uniforme) } else { m.bailar_como_chibi(uniforme) }
                m.escala = if entero || chibi { 1.0 } else { ENTRE_CHIBIS };
                return Ok(m);
            }
            let cual = if traje.is_empty() { format!("{id}") } else { format!("{id}_{traje}") };
            if entero || sin_chibi {
                let mut m = traer(format!("normales/{cual}"))?;
                m.bailar_como_chibi(uniforme);
                m.escala = if entero { 1.0 } else { ENTRE_CHIBIS };
                return Ok(m);
            }
            if traje.is_empty() {
                return Ok(uniforme);
            }
            let mut m = traer(format!("trajes/{cual}"))?;
            m.bailar_como(uniforme);
            anyhow::Ok(m)
        };
        self.aparte(
            move || cargar().map(Arc::new),
            move |a, r| match r {
                _ if a.vez != vez => {}
                Ok(m) => {
                    a.llega = None;
                    a.duraciones = m.animaciones.iter().map(|(n, x)| (n.clone(), x.duracion)).collect();
                    a.escena.lock().unwrap().chibi_nuevo = Some(m.clone());
                    a.modelo = Some(m);
                    a.vaiven = Default::default();
                }
                Err(e) => {
                    a.llega = None;
                    a.avisar(format!("{e:#}"));
                }
            },
        );
    }

    fn poner_personaje(&mut self, id: u32) {
        if id != self.personaje {
            self.personaje = id;
            self.cargar_personaje();
        }
        self.comentar();
    }

    fn comentar(&mut self) {
        let f = self.ficha();
        let c = match self.guardado.idioma {
            Idioma::Japones if !f.comentarios_jp.is_empty() => &f.comentarios_jp,
            _ if !f.comentarios_en.is_empty() => &f.comentarios_en,
            _ => &f.comentarios,
        };
        self.comentario = if c.is_empty() {
            self.t("¡Esta me encanta! ¿La bailamos, Entrenador?", "I love this one! Shall we dance, Trainer?").into()
        } else {
            c[rand::random_range(0..c.len())].clone()
        };
    }

    /// Cada canción tiene siempre su bailarina, su color de luces y su comentario.
    fn estrenar(&mut self, c: &Cancion) {
        let n = numero((&c.titulo, &c.artista));
        let id = self.guardado.personaje.filter(|p| self.datos.personajes.iter().any(|x| x.id == *p));
        let id = id.unwrap_or_else(|| self.datos.personajes[(n % self.datos.personajes.len() as u64) as usize].id);
        self.color_luz = 1 + (n >> 20) as usize % 5;
        self.poner_personaje(id);
        self.danza_nueva();
    }

    fn danza_nueva(&mut self) {
        let ahora = self.ahora();
        if let Some(b) = self.otro_baile() {
            self.danza.cambiar(Fase::Entrada, Some(b), ahora);
        }
    }

    fn otro_baile(&self) -> Option<String> {
        // Los tipos de baile del juego van por clase de canción; el color de la luz hace de clase.
        if let Some(b) = self.guardado.baile.as_ref().filter(|b| self.datos.bailes.iter().any(|x| x.nombre == **b)) {
            return Some(b.clone());
        }
        let tipo = self.color_luz as u32;
        let del_tipo: Vec<_> = self.datos.bailes.iter().filter(|b| b.tipos.contains(&tipo) && b.nombre != self.danza.baile).collect();
        let otros: Vec<_> = self.datos.bailes.iter().filter(|b| b.nombre != self.danza.baile).collect();
        let l = if del_tipo.is_empty() || rand::random_bool(0.3) { otros } else { del_tipo };
        (!l.is_empty()).then(|| l[rand::random_range(0..l.len())].nombre.clone())
    }

    fn bailar(&mut self) {
        let ahora = self.ahora();
        // Al elegir baile también se mueve, aunque no suene nada: así se ve cómo es.
        let baila = self.sonando() || matches!(self.panel, Some(Panel::Bailes | Panel::Trajes));
        let dura = self.duraciones.get(&self.danza.clip()).copied().unwrap_or(1.0).max(0.05) as f64;
        let lleva = ahora - self.danza.desde;
        match self.danza.fase {
            Fase::Quieta if baila => self.danza_nueva(),
            Fase::Entrada if lleva >= dura => {
                // Sin saltos: el bucle empieza justo donde acaba la entrada.
                self.danza.cambiar(Fase::Bucle, None, ahora);
                self.danza.antes = None;
            }
            Fase::Bucle => {
                let vueltas = lleva / dura;
                let basta = !baila || lleva > 14.0 && self.guardado.baile.is_none();
                if basta && vueltas.fract() * dura < 0.05 && vueltas >= 0.9 || !baila && lleva > dura {
                    self.danza.cambiar(Fase::Salida, None, ahora);
                }
            }
            // Y sigue con lo que estaba bailando.
            Fase::Gesto if lleva >= dura => self.danza.cambiar(if baila { Fase::Entrada } else { Fase::Quieta }, None, ahora),
            Fase::Salida if lleva >= dura => {
                if baila { self.danza_nueva() } else { self.danza.cambiar(Fase::Quieta, None, ahora) }
            }
            _ => {}
        }
        let Some(m) = &self.modelo else { return };
        let en = |clip: &str, desde: f64| {
            let d = self.duraciones.get(clip).copied().unwrap_or(1.0).max(0.05);
            let t = (ahora - desde) as f32;
            if clip.ends_with("_bucle") { t % d } else { t.min(d) }
        };
        let clip = self.danza.clip();
        let k = ((ahora - self.danza.desde) / FUNDIDO).clamp(0.0, 1.0) as f32;
        let mut capas = vec![];
        if let Some((a, desde)) = self.danza.antes.as_ref().filter(|_| k < 1.0) {
            capas.push(Capa { nombre: a, tiempo: en(a, *desde), peso: 1.0 });
        }
        let peso = if capas.is_empty() { 1.0 } else { k };
        capas.push(Capa { nombre: &clip, tiempo: en(&clip, self.danza.desde), peso });
        let dt = (ahora - self.vaiven.0).clamp(0.0, 0.1) as f32;
        self.vaiven.0 = ahora;
        let p = m.postura_con_tela(&capas, &mut self.vaiven.1, dt);
        self.escena.lock().unwrap().postura = Some((m.clone(), p));
    }

    // ---------------------------------------------------------------- reproducir

    /// Se muestra lo de otro programa solo si la caja no tiene nada propio puesto.
    fn en_externo(&self) -> Option<&Externo> {
        self.externo.as_ref().filter(|_| self.actual.is_none() && self.guardado.escuchar_otros)
    }

    fn sonando(&self) -> bool {
        match &self.actual {
            Some(_) => !self.pausada && !self.cargando,
            None => self.en_externo().is_some_and(|e| e.sonando),
        }
    }

    fn a_la_vista(&self) -> Option<Cancion> {
        self.actual.clone().or_else(|| {
            self.en_externo().map(|e| Cancion {
                fuente: Fuente::Externa(e.app.clone()),
                titulo: e.titulo.clone(),
                artista: e.artista.clone(),
                album: e.album.clone(),
                duracion: e.duracion,
                portada: e.portada.as_ref().map(|(k, _)| format!("memoria:{k}")),
                de: None,
            })
        })
    }

    fn callar(&mut self) {
        match self.actual.as_ref().map(|c| &c.fuente) {
            Some(Fuente::Archivo(_)) => {
                if let Some(a) = &self.altavoz {
                    a.parar();
                }
            }
            Some(Fuente::YouTube(_)) => {
                if let Some(y) = &mut self.yt {
                    let _ = y.mandar(&Orden::Pausa(true));
                }
            }
            Some(Fuente::Spotify(_)) if !self.pausada => self.con_spotify(|s| s.pausa(true), |_, _| {}),
            _ => {}
        }
    }

    fn poner(&mut self, c: Cancion, ajena: bool) {
        let misma_fuente = self.actual.as_ref().is_some_and(|a| std::mem::discriminant(&a.fuente) == std::mem::discriminant(&c.fuente));
        if !misma_fuente {
            self.callar();
        }
        if self.actual.is_none() && self.externo.as_ref().is_some_and(|e| e.sonando) && self.guardado.escuchar_otros {
            // Que no suenen dos cosas a la vez.
            let _ = self.mandos.send(Mando::Alternar);
        }
        self.turno += 1;
        let turno = self.turno;
        self.estrenar(&c);
        self.ajena = ajena;
        self.segundo = 0.0;
        self.duracion = c.duracion;
        self.pausada = false;
        (self.anuncio, self.saltable) = (false, false);
        self.umazed_a = None;
        self.puesta_a = self.ahora();
        let otra_vuelta = self.guardado.en_bucle && self.actual.as_ref().is_some_and(|a| a.fuente == c.fuente);
        self.cargando = !matches!(c.fuente, Fuente::Archivo(_));
        self.guardado.anotar(&c);
        self.cambiado();
        self.actual = Some(c.clone());
        self.mirar_likes(&c);
        let contada = self.ya_contadas.iter().position(|f| *f == c.fuente).map(|i| self.ya_contadas.swap_remove(i)).is_some();
        if !otra_vuelta && !contada {
            self.contar_a_los_amigos(&c);
        }
        let r = match &c.fuente {
            Fuente::Archivo(p) => self.poner_archivo(p.clone()),
            Fuente::YouTube(id) => self.poner_youtube(id.clone()),
            Fuente::Spotify(uri) => {
                self.sp_visto = false;
                self.sp_consulta = self.ahora() + 2.0;
                let (uri, v) = (uri.clone(), self.guardado.volumen);
                self.con_spotify(
                    move |s| {
                        s.poner(&uri)?;
                        let _ = s.volumen(v); // hay aparatos que no lo permiten
                        Ok::<_, anyhow::Error>(())
                    },
                    move |a, r| {
                        if a.turno == turno {
                            a.cargando = false;
                            if let Err(e) = r {
                                a.fallo(format!("{e:#}"));
                            }
                        }
                    },
                );
                Ok(())
            }
            Fuente::Externa(_) => Ok(()),
        };
        if let Err(e) = r {
            self.fallo(format!("{e:#}"));
        }
    }

    fn poner_archivo(&mut self, p: PathBuf) -> Result<()> {
        if self.altavoz.is_none() {
            self.altavoz = Some(Altavoz::nuevo()?);
        }
        let a = self.altavoz.as_ref().unwrap();
        a.volumen(self.guardado.volumen);
        if !p.exists()
            && let Some(r) = self.audio_del_juego(&p)
        {
            a.parar();
            self.cargando = true;
            let turno = self.turno;
            self.aparte(
                move || crate::hca::Musica::abrir(&r).map_err(|e| e.context("No he podido abrir esa canción del juego")),
                move |a, r| {
                    if a.turno != turno || !a.cargando {
                        return;
                    }
                    a.cargando = false;
                    match (r, &a.altavoz) {
                        (Ok(m), Some(x)) => {
                            x.poner_del_juego(m, a.pausada);
                            a.fallos = 0;
                        }
                        (Err(e), _) => a.fallo(format!("{e:#}")),
                        _ => {}
                    }
                },
            );
            return Ok(());
        }
        a.poner(&p)?;
        self.fallos = 0;
        Ok(())
    }

    /// El archivo del juego con la música de `modelos/musica/<id>.ogg`, que es como se guardan sus canciones.
    fn audio_del_juego(&self, p: &std::path::Path) -> Option<PathBuf> {
        let suya = p.parent()?.ends_with("modelos/musica");
        self.audios.get(p.file_stem()?.to_str()?).filter(|r| suya && r.exists()).cloned()
    }

    /// El navegador interno, abierto si no lo estaba.
    fn abrir_yt(&mut self) -> Result<&mut VentanaYt> {
        if self.yt.is_none() {
            // Un perfil propio: no toca el navegador de la persona.
            let d = self.en.join("navegador");
            std::fs::create_dir_all(&d)?;
            self.yt = Some(VentanaYt::abrir(&d, &self.en.join("extensiones"), self.yt_avisos.0.clone(), self.ctx.clone())?);
        }
        Ok(self.yt.as_mut().unwrap())
    }

    fn cerrar_yt(&mut self) {
        if let Some(y) = self.yt.take() {
            // Canal nuevo: lo que aún diga la vieja al cerrarse ya no va con nadie.
            self.yt_avisos = mpsc::channel();
            std::thread::spawn(move || drop(y)); // espera a que se cierre
        }
        (self.yt_visible, self.yt_opciones, self.yt_vieja) = (false, false, false);
        (self.recuadro, self.recuadro_puesto) = (None, false);
    }

    fn suena_yt(&self) -> bool {
        matches!(self.actual.as_ref().map(|c| &c.fuente), Some(Fuente::YouTube(_)))
    }

    fn poner_youtube(&mut self, id: String) -> Result<()> {
        if std::mem::take(&mut self.yt_vieja) {
            self.cerrar_yt();
        }
        let v = self.guardado.volumen;
        let y = self.abrir_yt()?;
        y.mandar(&Orden::Volumen(v))?;
        y.mandar(&Orden::Poner(id))
    }

    /// Una canción no ha podido sonar: se dice y se pasa a la siguiente, sin entrar en bucle.
    fn fallo(&mut self, s: String) {
        self.avisar(s);
        // Lo que no ha llegado a sonar no cuenta como escuchado.
        if let Some(c) = &self.actual {
            self.guardado.historial.retain(|a| a.cancion.fuente != c.fuente || a.veces > 1 || a.umazed > 0);
        }
        self.fallos += 1;
        self.cargando = false;
        if self.fallos < 3 && (!self.guardado.cola.is_empty() || self.guardado.peticiones_ajenas) {
            let mala = self.actual.as_ref().map(|c| c.fuente.clone());
            self.siguiente();
            // Si no, «Atrás» volvería siempre a la que no suena.
            self.pasadas.retain(|c| Some(&c.fuente) != mala.as_ref());
        } else {
            self.pausada = true;
        }
    }

    /// La ventana de YouTube Music es un navegador entero, con lo que gasta: sin canciones suyas
    /// puestas ni esperando, se cierra. La siguiente la vuelve a abrir.
    fn cerrar_yt_ociosa(&mut self) {
        let suya = |c: Option<&Cancion>| c.is_some_and(|c| matches!(c.fuente, Fuente::YouTube(_)));
        let ahora = self.ahora();
        if self.yt_visible || self.yt_opciones || suya(self.actual.as_ref()) || suya(self.guardado.cola.first()) {
            self.yt_util = ahora;
        } else if self.yt.is_some() && ahora - self.yt_util > 20.0 {
            self.cerrar_yt();
        }
    }

    /// La canción ha llegado al final: otra vez, si está el bucle puesto, o la que toque.
    fn acabada(&mut self) {
        match self.actual.clone() {
            // Lo que se acaba nada más empezar no se repite: sería un bucle sin fin.
            Some(c) if self.guardado.en_bucle && self.ahora() - self.puesta_a > 1.0 => {
                let (dado, ajena) = (self.umazed_a.take(), self.ajena);
                self.poner(c, ajena);
                self.umazed_a = dado;
            }
            _ => self.siguiente(),
        }
    }

    fn siguiente(&mut self) {
        if self.en_externo().is_some() && self.guardado.cola.is_empty() {
            let _ = self.mandos.send(Mando::Siguiente);
            return;
        }
        if let Some(c) = self.actual.clone() {
            self.pasadas.push(c);
        }
        if !self.guardado.cola.is_empty() {
            let c = self.guardado.cola.remove(0);
            return self.poner(c, false);
        }
        let otra = self.guardado.peticiones_ajenas.then(|| self.peticion_ajena()).flatten();
        match otra {
            Some(c) => self.poner(c, true),
            None => {
                self.callar();
                self.actual = None;
                self.cargando = false;
            }
        }
    }

    /// Con qué nombre se guardan los «me gusta» de una canción; solo las de YouTube y las del juego tienen.
    fn clave_likes(c: &Cancion) -> Option<String> {
        match &c.fuente {
            Fuente::YouTube(id) => Some(format!("yt:{id}")),
            Fuente::Archivo(p) if c.portada.as_ref().is_some_and(|x| x.starts_with("juego:")) => Some(format!("juego:{}", p.file_stem()?.to_str()?)),
            _ => None,
        }
    }

    /// Los de YouTube más los Umazed! dados aquí.
    fn likes_de(&self, c: &Cancion) -> u64 {
        let mios = self.guardado.historial.iter().find(|a| a.cancion.fuente == c.fuente).map_or(0, |a| a.umazed);
        let suyos = Self::clave_likes(c).and_then(|k| self.guardado.likes.get(&k)).map_or(0, |l| l.cuantos);
        suyos + mios as u64
    }

    /// Pregunta a YouTube cuántos «me gusta» tiene la que empieza, como mucho una vez al día por canción.
    fn mirar_likes(&mut self, c: &Cancion) {
        let Some(clave) = Self::clave_likes(c) else { return };
        let hoy = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let antes = self.guardado.likes.get(&clave);
        if self.ahora() < self.likes_a || antes.is_some_and(|l| hoy < l.cuando + 86400) {
            return;
        }
        let video = match &c.fuente {
            Fuente::YouTube(id) => Some(id.clone()),
            _ => antes.map(|l| l.video.clone()),
        };
        let titulos = clave.strip_prefix("juego:").and_then(|n| self.datos.canciones.iter().find(|x| x.id.to_string() == n)).map(|x| (x.titulo_jp.clone(), x.titulo_en.clone()));
        self.aparte(
            move || {
                let video = match (video, titulos) {
                    (Some(v), _) => v,
                    (None, Some((jp, en))) => match youtube::buscar_del_juego(&jp, &en)?.fuente {
                        Fuente::YouTube(id) => id,
                        _ => anyhow::bail!("sin vídeo"),
                    },
                    _ => anyhow::bail!("sin vídeo"),
                };
                Ok(Likes { cuantos: youtube::likes(&video)?, video, cuando: hoy })
            },
            move |a, r: Result<Likes>| match r {
                Ok(l) => {
                    a.guardado.likes.insert(clave, l);
                    a.cambiado();
                }
                // Es un adorno: si no se puede, se queda con los de aquí y no se insiste en un rato.
                Err(_) => a.likes_a = a.ahora() + 600.0,
            },
        );
    }

    /// "Las demás" piden canciones que ya han sonado antes; sobre todo, las más queridas.
    fn peticion_ajena(&self) -> Option<Cancion> {
        let ultima = self.actual.as_ref().map(|c| &c.fuente);
        let l: Vec<&Anotada> = self.guardado.historial.iter().filter(|a| Some(&a.cancion.fuente) != ultima && self.se_puede(&a.cancion)).collect();
        let total: u32 = l.iter().map(|a| 2 + a.umazed.min(20)).sum();
        let mut n = (total > 0).then(|| rand::random_range(0..total))?;
        l.into_iter().find(|a| {
            let p = 2 + a.umazed.min(20);
            if n < p { true } else { n -= p; false }
        }).map(|a| a.cancion.clone())
    }

    fn se_puede(&self, c: &Cancion) -> bool {
        match &c.fuente {
            Fuente::Archivo(p) => p.exists() || self.audio_del_juego(p).is_some(),
            Fuente::YouTube(_) => true,
            Fuente::Spotify(_) => self.sp_conectado,
            Fuente::Externa(_) => false,
        }
    }

    fn anterior(&mut self) {
        if self.en_externo().is_some() {
            let _ = self.mandos.send(Mando::Anterior);
        } else if let Some(c) = self.pasadas.pop() {
            // La de ahora vuelve a esperar la primera: «Siguiente» regresa a ella.
            if let Some(a) = self.actual.clone() {
                self.ya_contadas.push(a.fuente.clone());
                self.guardado.cola.insert(0, a);
            }
            self.ya_contadas.push(c.fuente.clone());
            self.fallos = 0;
            self.poner(c, false);
        } else {
            self.ir(0.0);
        }
    }

    fn pausar(&mut self) {
        let Some(c) = &self.actual else {
            if self.en_externo().is_some() {
                let _ = self.mandos.send(Mando::Alternar);
            } else {
                self.siguiente();
            }
            return;
        };
        self.pausada = !self.pausada;
        let si = self.pausada;
        match &c.fuente {
            Fuente::Archivo(p) => {
                let p = p.clone();
                let acabada = self.altavoz.as_ref().is_none_or(|a| a.terminado());
                if !si && acabada {
                    if let Err(e) = self.poner_archivo(p) {
                        self.fallo(format!("{e:#}"));
                    }
                } else if let Some(a) = &self.altavoz {
                    a.pausa(si);
                }
            }
            Fuente::YouTube(id) => {
                let id = id.clone();
                let r = match &mut self.yt {
                    Some(y) => y.mandar(&Orden::Pausa(si)),
                    None if !si => self.poner_youtube(id),
                    None => Ok(()),
                };
                if let Err(e) = r {
                    self.avisar(format!("{e:#}"));
                }
            }
            Fuente::Spotify(_) => {
                self.sp_consulta = self.ahora() + 2.0;
                self.con_spotify(move |s| s.pausa(si), |a, r| if let Err(e) = r { a.avisar(format!("{e:#}")) });
            }
            Fuente::Externa(_) => {}
        }
    }

    fn ir(&mut self, s: f32) {
        self.segundo = s;
        match self.actual.as_ref().map(|c| &c.fuente) {
            Some(Fuente::Archivo(_)) => {
                if let Some(a) = &self.altavoz {
                    a.ir(s);
                }
            }
            Some(Fuente::YouTube(_)) => {
                if let Some(y) = &mut self.yt {
                    let _ = y.mandar(&Orden::Ir(s));
                }
            }
            Some(Fuente::Spotify(_)) => {
                self.sp_consulta = self.ahora() + 2.0;
                self.con_spotify(move |x| x.ir(s), |_, _| {});
            }
            _ => {
                let _ = self.mandos.send(Mando::Ir(s));
            }
        }
    }

    fn volumen(&mut self, v: f32) {
        self.guardado.volumen = v.clamp(0.0, 1.0);
        let v = self.guardado.volumen;
        self.cambiado();
        if let Some(a) = &self.altavoz {
            a.volumen(v);
        }
        if let Some(y) = &mut self.yt {
            let _ = y.mandar(&Orden::Volumen(v));
        }
        if matches!(self.actual.as_ref().map(|c| &c.fuente), Some(Fuente::Spotify(_))) {
            self.con_spotify(move |s| s.volumen(v), |_, _| {});
        }
    }

    fn pedir(&mut self, c: Cancion, ya: bool) {
        // Pedirla otra vez sí cuenta.
        self.ya_contadas.retain(|f| *f != c.fuente);
        if ya || self.actual.is_none() || self.ajena || self.pausada && self.guardado.cola.is_empty() {
            if let Some(a) = self.actual.clone() {
                self.pasadas.push(a);
            }
            self.fallos = 0;
            self.poner(c, false);
            self.panel = None;
        } else {
            let s = self.t("Añadida a la cola", "Added to the queue");
            self.avisar(format!("{s}: {}", c.titulo));
            self.guardado.cola.push(c);
            self.cambiado();
        }
    }

    // ---------------------------------------------------------------- lo que llega de fuera

    fn atender(&mut self) {
        let ahora = self.ahora();
        while let Ok(c) = self.cambios.try_recv() {
            c(self);
        }
        self.imagenes.recibir();
        while let Ok(e) = self.externo_rx.try_recv() {
            let clave = |e: &Option<Externo>| e.as_ref().map(|e| (e.titulo.clone(), e.artista.clone()));
            let otra = clave(&e) != clave(&self.externo);
            if let Some((k, b)) = e.as_ref().and_then(|e| e.portada.as_ref()) {
                self.imagenes.aportar(&format!("memoria:{k}"), b);
            }
            self.externo = e;
            if otra && self.en_externo().is_some() {
                let c = self.a_la_vista().unwrap();
                self.estrenar(&c);
            }
        }
        while let Ok(a) = self.yt_avisos.1.try_recv() {
            let suya = |x: &str| matches!(self.actual.as_ref().map(|c| &c.fuente), Some(Fuente::YouTube(id)) if id == x);
            match a {
                Aviso::Estado { id, segundo, duracion, pausa, anuncio, saltable, boton, volumen } if suya(&id) => {
                    self.yt_volumen = volumen;
                    (self.anuncio, self.saltable, self.boton_de_yt) = (anuncio, saltable, boton);
                    if !boton {
                        self.recuadro = None; // ya se ha quitado solo
                    }
                    if anuncio {
                        self.cargando = false;
                    } else {
                        if !pausa && segundo > 0.0 {
                            self.cargando = false;
                            self.fallos = 0;
                        }
                        self.segundo = segundo;
                        self.duracion = if duracion > 0.0 { duracion } else { self.duracion };
                    }
                    if !self.cargando {
                        self.pausada = pausa;
                    }
                }
                Aviso::Terminada(id) if suya(&id) => self.acabada(),
                Aviso::NecesitaAtencion => {
                    let s = self.t("YouTube Music te pide algo en su ventana", "YouTube Music needs you in its window");
                    self.avisar(s);
                }
                Aviso::Visible(v) => self.yt_visible = v,
                Aviso::Opciones(v) => self.yt_opciones = v,
                Aviso::Extension { carpeta, vale } => {
                    if vale { self.extensiones_mal.remove(&carpeta) } else { self.extensiones_mal.insert(carpeta) };
                }
                Aviso::Recuadro(v) => {
                    self.recuadro_puesto = v;
                    self.recuadro_desde = ahora;
                }
                Aviso::Cerrado => {
                    self.yt = None;
                    (self.yt_visible, self.yt_opciones, self.yt_vieja) = (false, false, false);
                    self.recuadro = None;
                    self.recuadro_puesto = false;
                    if matches!(self.actual.as_ref().map(|c| &c.fuente), Some(Fuente::YouTube(_))) {
                        self.pausada = true;
                        self.cargando = false;
                    }
                }
                _ => {}
            }
        }
        self.cerrar_yt_ociosa();
        let dt = self.ctx.input(|i| i.stable_dt).min(0.5);
        match self.actual.as_ref().map(|c| c.fuente.clone()) {
            Some(Fuente::Archivo(_)) => {
                if let Some(a) = &self.altavoz
                    && !self.pausada
                    && !self.cargando
                {
                    self.segundo = a.segundo();
                    if a.terminado() {
                        self.acabada();
                    }
                }
            }
            Some(Fuente::Spotify(uri)) => {
                if self.sonando() {
                    self.segundo = (self.segundo + dt).min(self.duracion.max(1.0));
                }
                if ahora > self.sp_consulta && !self.cargando && !self.sp_ocupado {
                    self.sp_ocupado = true;
                    let turno = self.turno;
                    self.con_spotify(|s| s.estado(), move |a, r| a.visto_en_spotify(turno, &uri, r));
                }
            }
            _ => {}
        }
        if self.guardar_a.is_some_and(|t| ahora > t) {
            self.guardar();
        }
        let soltados = self.ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_owned()).collect::<Vec<_>>());
        // Los de un mod, todos a la vez: pueden ser las piezas de uno solo.
        let (de_mods, otros): (Vec<_>, Vec<_>) = soltados.into_iter().partition(|f| self.panel == Some(Panel::Mods) || panel_mods::parece(f));
        if !de_mods.is_empty() {
            self.anadir_mods(|| de_mods);
            self.panel = Some(Panel::Mods);
        }
        for f in otros {
            if self.panel == Some(Panel::Pedir) && self.pestana == Pestana::Playlists && self.es_mia(self.playlist) {
                self.archivos_a_playlist(self.playlist, || vec![f]);
            } else if f.is_dir() {
                self.leer_carpeta(f);
            } else if locales::es_audio(&f) {
                self.pedir(locales::leer(&f), false);
            }
        }
    }

    fn visto_en_spotify(&mut self, turno: u64, uri: &str, r: Result<spotify::Sonando>) {
        self.sp_ocupado = false;
        self.sp_consulta = self.ahora() + 3.0;
        if self.turno != turno {
            return;
        }
        match r {
            Ok(e) if e.uri == uri && (e.sonando || e.segundo > 0.5) => {
                self.sp_visto = true;
                self.fallos = 0;
                self.segundo = e.segundo;
                self.duracion = e.duracion;
                self.pausada = !e.sonando;
            }
            // Ya no es la nuestra, o se ha quedado parada en el principio: ha terminado.
            Ok(_) if self.sp_visto && !self.pausada => self.acabada(),
            Ok(_) => {}
            Err(e) => {
                self.sp_consulta += 10.0;
                self.avisar(format!("{e:#}"));
            }
        }
    }

    // ---------------------------------------------------------------- buscar

    fn buscar(&mut self) {
        let p = self.pestana;
        self.sp_abierta = None;
        let q = self.textos.get(&p).cloned().unwrap_or_default().trim().to_owned();
        if q.is_empty() || !matches!(p, Pestana::YouTube | Pestana::Spotify) {
            return;
        }
        // El enlace de una playlist entera va a su pestaña, esté donde esté.
        if crate::app::playlists::clave_de(&q).is_some() {
            self.textos.remove(&p);
            return self.anadir_playlist(&q);
        }
        let l = self.listas.entry(p).or_default();
        l.turno += 1;
        l.buscando = true;
        l.error = None;
        let turno = l.turno;
        let luego = move |a: &mut App, r| a.encontrado(p, turno, r);
        if p == Pestana::YouTube {
            self.aparte(move || youtube::buscar_canciones(&q), luego);
        } else {
            self.con_spotify(move |s| s.buscar(&q), luego);
        }
    }

    fn encontrado(&mut self, p: Pestana, turno: u64, r: Result<Vec<Cancion>>) {
        let vacio = self.t("No he encontrado nada", "Nothing found");
        let l = self.listas.entry(p).or_default();
        if l.turno != turno {
            return;
        }
        l.buscando = false;
        match r {
            Ok(c) => {
                l.error = c.is_empty().then(|| vacio.into());
                l.canciones = c;
                if self.pestana == p {
                    self.elegida = 0;
                }
            }
            Err(e) => l.error = Some(crate::idiomas::error(&format!("{e:#}"), self.guardado.idioma)),
        }
    }

    fn leer_carpeta(&mut self, d: PathBuf) {
        self.guardado.carpeta_musica = Some(d.clone());
        self.cambiado();
        let l = self.listas.entry(Pestana::Locales).or_default();
        l.turno += 1;
        l.canciones.clear();
        l.buscando = true;
        l.error = None;
        let (turno, tx, ctx) = (l.turno, self.mandar_cambio.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let mandar = |f: Cambio| {
                ctx.request_repaint();
                tx.send(f).is_ok()
            };
            locales::recorrer(d, |tanda| {
                mandar(Box::new(move |a: &mut App| {
                    let l = a.listas.entry(Pestana::Locales).or_default();
                    if l.turno == turno {
                        l.canciones.extend(tanda);
                    }
                }))
            });
            mandar(Box::new(move |a: &mut App| {
                let l = a.listas.entry(Pestana::Locales).or_default();
                if l.turno == turno {
                    l.buscando = false;
                    l.canciones.sort_by_cached_key(|c| (c.artista.to_lowercase(), c.album.to_lowercase(), c.titulo.to_lowercase()));
                }
            }));
        });
    }

    fn cargar_listas_spotify(&mut self) {
        self.con_spotify(
            |s| s.listas(),
            |a, r| match r {
                Ok(l) => a.sp_listas = l,
                Err(e) => a.avisar(format!("{e:#}")),
            },
        );
    }
}
