//! El reproductor de YouTube Music: la web oficial en su propia ventana y su propio
//! proceso. Recibe órdenes por la entrada estándar y avisa de lo que pasa por la salida.
//! La ventana está oculta salvo que haga falta (iniciar sesión, un vídeo que no arranca...).

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, Write},
    path::PathBuf,
    time::{Duration, Instant},
};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use wry::{MemoryUsageLevel, WebContext, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

#[derive(Debug, Serialize, Deserialize)]
pub enum Orden {
    Poner(String),
    Pausa(bool),
    Ir(f32),
    Volumen(f32),
    Mostrar(bool),
    /// Enseña la ventana hasta que acabe el anuncio, para que la persona pulse «Saltar».
    VerAnuncio,
    Salir,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Aviso {
    Estado { id: String, segundo: f32, duracion: f32, pausa: bool, anuncio: bool, saltable: bool, volumen: f32 },
    Terminada(String),
    /// La web pide algo a la persona: se ha enseñado la ventana.
    NecesitaAtencion,
    Visible(bool),
    Cerrado,
}

/// Lo que cuenta la página cada medio segundo.
#[derive(Deserialize)]
struct Pagina {
    host: String,
    id: Option<String>,
    t: f32,
    d: f32,
    pausa: bool,
    anuncio: bool,
    saltable: bool,
    fin: bool,
    /// La que la web ha intentado poner por su cuenta.
    #[serde(default)]
    salto: Option<String>,
    /// De 0 a 100; -1 si aún no hay reproductor.
    vol: f32,
}

const VIGILANTE: &str = r#"(()=>{
  if (window.top !== window || window.__uma) return; window.__uma = { vol: 0, fin: false };
  // La web pregunta "¿seguro que quieres salir?" si suena algo: con la ventana oculta, eso
  // dejaría la canción siguiente esperando para siempre. Este es el primero en enterarse.
  window.addEventListener('beforeunload', e => e.stopImmediatePropagation(), true);
  const U = window.__uma, rep = () => document.querySelector('#movie_player');
  const id = () => new URLSearchParams(location.search).get('v');
  const anuncio = () => !!document.querySelector('.ad-showing');
  // Si ya se puede pulsar «Saltar». Solo se mira: lo pulsa la persona, en esta ventana.
  const saltable = () => anuncio() && [...document.querySelectorAll('.ytp-skip-ad-button, .ytp-ad-skip-button-modern, .ytp-ad-skip-button')].some(b => b.offsetParent && !b.disabled);
  const contar = fin => { const v = document.querySelector('video'); window.ipc.postMessage(JSON.stringify({
    host: location.host, id: U.mia || id(), t: v ? v.currentTime : 0, d: v && isFinite(v.duration) ? v.duration : 0,
    pausa: v ? v.paused : true, anuncio: anuncio(), saltable: saltable(), fin, salto: U.salto,
    vol: (p => p && p.getVolume ? (p.isMuted() ? 0 : p.getVolume()) : -1)(rep()) })); };
  // Al acabar, la web pasaría sola a otra canción: aquí manda la cola de la caja.
  // `mia` es la que pidió la caja; `suena`, cómo la llama el reproductor (a veces con otro id).
  U.mia = location.pathname === '/watch' ? id() : null; U.suena = null; U.toque = -1e9;
  const callar = () => document.querySelectorAll('video').forEach(v => v.pause());
  const acabar = () => { if (anuncio() || U.fin) return; U.fin = true; callar(); contar(true); };
  // Si la persona elige otra en esta ventana, se respeta; y cuando esa acabe, sigue la caja.
  for (const e of ['pointerdown', 'keydown']) window.addEventListener(e, e => { if (e.isTrusted) U.toque = performance.now(); }, true);
  const vigilar = () => {
    const p = rep(), v = document.querySelector('video');
    if (!U.mia || !p || !p.getVideoData || !v || anuncio()) return;
    const ahora = (p.getVideoData() || {}).video_id, tocado = performance.now() - U.toque < 4000;
    if (U.fin) { if (!v.paused) { if (tocado) { U.fin = false; U.suena = ahora; } else callar(); } return; }
    if (!ahora || v.paused && !U.suena) return;
    if (!U.suena) U.suena = ahora;
    if (ahora !== U.suena) {
      if (tocado) U.suena = ahora; else { console.warn('salto'); U.salto = ahora; acabar(); }
      return;
    }
    const quedan = Math.min(v.duration - v.currentTime, p.getDuration() > 5 ? p.getDuration() - p.getCurrentTime() : 1e9);
    if (v.duration > 5 && v.currentTime > 1 && quedan < 0.35) acabar();
    // El último aviso puede llegar tarde: se deja una alarma para el momento justo.
    else if (quedan < 2.5) { clearTimeout(U.alarma); U.alarma = setTimeout(vigilar, Math.max(20, (quedan - 0.3) * 1000)); }
  };
  document.addEventListener('ended', e => { if (e.target.tagName === 'VIDEO') acabar(); }, true);
  for (const e of ['timeupdate', 'play', 'playing', 'loadeddata', 'durationchange']) document.addEventListener(e, vigilar, true);
  setInterval(vigilar, 250);
  window.__uma.volumen = x => { window.__uma.vol = x; const p = document.querySelector('#movie_player');
    if (p && p.setVolume) { p.unMute(); p.setVolume(Math.round(x * 100)); } };
  setInterval(() => { contar(false); }, 500);
  let puesto = null; setInterval(() => { const p = document.querySelector('#movie_player');
    if (p && p.setVolume && puesto !== id()) { puesto = id(); window.__uma.volumen(window.__uma.vol); } }, 300);
})();"#;

/// En el aviso de cookies, «Rechazar todo»: solo las necesarias, y así no hay que enseñar la ventana. El
/// formulario de rechazar es el que lleva `set_eom` a true; el de aceptar, a false.
const SIN_COOKIES: &str = r#"(()=>{
  const U = window.__uma, f = [...document.forms].find(f => f.querySelector('input[name=set_eom][value=true]'));
  const b = f && f.querySelector('button, input[type=submit]');
  if (b && U && !U.rechazado) { U.rechazado = true; b.click(); }
})()"#;

enum Interno {
    Orden(Orden),
    Pagina(Pagina),
}

fn avisar(a: &Aviso) {
    let mut s = std::io::stdout().lock();
    let _ = serde_json::to_writer(&mut s, a);
    let _ = s.write_all(b"\n").and_then(|_| s.flush());
}

pub fn ejecutar(datos: PathBuf) -> Result<()> {
    let bucle = EventLoopBuilder::<Interno>::with_user_event().build();
    let ventana = WindowBuilder::new()
        .with_title("Umajukebox · YouTube Music")
        .with_inner_size(LogicalSize::new(1000.0, 720.0))
        .with_visible(false)
        .build(&bucle)?;

    let puente = bucle.create_proxy();
    std::thread::spawn(move || {
        for linea in std::io::stdin().lock().lines().map_while(Result::ok) {
            if let Ok(o) = serde_json::from_str(&linea) {
                let _ = puente.send_event(Interno::Orden(o));
            }
        }
        // Si la caja se cierra (o falla), esta ventana no se queda huérfana sonando.
        let _ = puente.send_event(Interno::Orden(Orden::Salir));
    });

    let puente = bucle.create_proxy();
    let mut contexto = WebContext::new(Some(datos));
    let web = WebViewBuilder::new_with_web_context(&mut contexto)
        .with_initialization_script(VIGILANTE)
        .with_autoplay(true)
        .with_additional_browser_args("--autoplay-policy=no-user-gesture-required --disable-features=msWebOOUI,msPdfOOUI \
             --disable-background-timer-throttling --disable-renderer-backgrounding --disable-backgrounding-occluded-windows \
             --disable-gpu --disable-extensions --renderer-process-limit=1")
        .with_ipc_handler(move |m| {
            if let Ok(p) = serde_json::from_str(m.body()) {
                let _ = puente.send_event(Interno::Pagina(p));
            }
        })
        .build(&ventana)?;
    // Casi siempre está oculta y solo se oye: que gaste lo menos posible.
    let _ = web.set_memory_usage_level(MemoryUsageLevel::Low);

    let mut pedida: Option<(String, Instant)> = None;
    let mut volumen = 0.7f32;
    let mut avisado = false;
    let mut volumen_puesto = false;
    let mut en_puerta: Option<Instant> = None;
    let mut quiere_pausa = false;
    let mut terminada = false;
    // La ventana se ha abierto por un anuncio, y desde cuándo no hay ninguno: a veces van dos seguidos.
    let mut por_anuncio = false;
    let mut sin_anuncio: Option<Instant> = None;
    bucle.run(move |evento, _, control| {
        *control = ControlFlow::Wait;
        let ejecutar = |js: &str| drop(web.evaluate_script(js));
        match evento {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                por_anuncio = false;
                ventana.set_visible(false);
                avisar(&Aviso::Visible(false));
            }
            Event::UserEvent(Interno::Orden(o)) => match o {
                Orden::Poner(id) => {
                    // El id viene de internet: solo se admite lo que puede ser un id.
                    if id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
                        let _ = web.load_url(&format!("https://music.youtube.com/watch?v={id}"));
                        pedida = Some((id, Instant::now()));
                        avisado = false;
                        volumen_puesto = false;
                        quiere_pausa = false;
                        terminada = false;
                    }
                }
                Orden::Pausa(si) => {
                    quiere_pausa = si;
                    ejecutar(if si {
                        "(v=>v&&v.pause())(document.querySelector('video'))"
                    } else {
                        terminada = false;
                        "window.__uma&&(window.__uma.fin=false);(v=>v&&v.play())(document.querySelector('video'))"
                    });
                }
                Orden::Ir(s) => {
                    terminada = false;
                    ejecutar(&format!("window.__uma&&(window.__uma.fin=false);(v=>{{if(v)v.currentTime={s}}})(document.querySelector('video'))"));
                }
                Orden::Volumen(v) => {
                    volumen = v;
                    ejecutar(&format!("window.__uma&&window.__uma.volumen({v})"));
                }
                Orden::VerAnuncio => {
                    // Si ya la había abierto la persona, luego no se le cierra.
                    por_anuncio |= !ventana.is_visible();
                    sin_anuncio = None;
                    ventana.set_visible(true);
                    ventana.set_minimized(false);
                    ventana.set_focus();
                    avisar(&Aviso::Visible(true));
                }
                Orden::Mostrar(si) => {
                    por_anuncio = false;
                    ventana.set_visible(si);
                    let _ = web.set_memory_usage_level(if si { MemoryUsageLevel::Normal } else { MemoryUsageLevel::Low });
                    if si {
                        ventana.set_minimized(false);
                        ventana.set_focus();
                    }
                    avisar(&Aviso::Visible(si));
                }
                Orden::Salir => *control = ControlFlow::Exit,
            },
            Event::UserEvent(Interno::Pagina(p)) => {
                sin_anuncio = if p.anuncio { None } else { sin_anuncio.or(Some(Instant::now())) };
                if por_anuncio && sin_anuncio.is_some_and(|t| t.elapsed() > Duration::from_millis(1200)) {
                    por_anuncio = false;
                    ventana.set_visible(false);
                    avisar(&Aviso::Visible(false));
                }
                let cookies = p.host.starts_with("consent.");
                // Con la ventana a la vista, que elija la persona.
                if cookies && !ventana.is_visible() {
                    ejecutar(SIN_COOKIES);
                }
                let Some((id, desde)) = &pedida else { return };
                let en_su_sitio = p.host == "music.youtube.com" && p.id.as_deref() == Some(id);
                if en_su_sitio && p.fin {
                    if let Some(s) = &p.salto {
                        eprintln!("YouTube Music quería seguir con {s}: parada");
                    }
                    if !std::mem::replace(&mut terminada, true) {
                        avisar(&Aviso::Terminada(id.clone()));
                    }
                } else if en_su_sitio {
                    // Con la ventana oculta manda la caja; si está a la vista, también vale su mando.
                    let distinto = p.vol >= 0.0 && (p.vol - (volumen * 100.0).round()).abs() > 1.0;
                    if distinto && (!volumen_puesto || !ventana.is_visible()) {
                        ejecutar(&format!("window.__uma&&window.__uma.volumen({volumen})"));
                    } else if p.vol >= 0.0 {
                        volumen_puesto = true;
                    }
                    avisar(&Aviso::Estado { id: id.clone(), segundo: p.t, duracion: p.d, pausa: p.pausa, anuncio: p.anuncio, saltable: p.saltable, volumen: p.vol });
                }
                // Inicio de sesión, vídeo que no arranca o cookies que no se dejan rechazar: que lo vea la persona.
                let parado = p.pausa && p.t < 0.1 && !quiere_pausa && !terminada && desde.elapsed() > Duration::from_secs(12);
                // A veces esas páginas pasan solas: solo se enseña la ventana si se quedan.
                let puerta = cookies || p.host.starts_with("accounts.");
                en_puerta = if puerta { en_puerta.or(Some(Instant::now())) } else { None };
                let espera = en_puerta.is_some_and(|t| t.elapsed() > Duration::from_millis(if cookies { 8000 } else { 1500 }));
                if !avisado && (parado && !puerta || espera) {
                    avisado = true;
                    eprintln!("YouTube Music pide atención en {} (segundo {})", p.host, p.t);
                    ventana.set_visible(true);
                    ventana.set_focus();
                    avisar(&Aviso::NecesitaAtencion);
                    avisar(&Aviso::Visible(true));
                }
            }
            _ => {}
        }
    });
}
