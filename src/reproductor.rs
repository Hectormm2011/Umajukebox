use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{BufRead, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tao::{
    dpi::LogicalSize,
    event::{Event, StartCause, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    platform::windows::WindowExtWindows,
    window::{Window, WindowBuilder},
};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{ClientToScreen, CreateRoundRectRgn, SetWindowRgn},
    UI::WindowsAndMessaging::*,
};
use webview2_com::{
    BrowserExtensionRemoveCompletedHandler, ProfileAddBrowserExtensionCompletedHandler, ProfileGetBrowserExtensionsCompletedHandler,
    Microsoft::Web::WebView2::Win32::{ICoreWebView2_13, ICoreWebView2BrowserExtension, ICoreWebView2Profile7},
    take_pwstr,
};
use windows::core::{HSTRING, Interface, PWSTR};
use wry::{MemoryUsageLevel, WebContext, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

#[derive(Debug, Serialize, Deserialize)]
pub enum Orden {
    Poner(String),
    Pausa(bool),
    Ir(f32),
    Volumen(f32),
    Mostrar(bool),
    Opciones { carpeta: String, pagina: String, titulo: String },
    VerAnuncio,
    Recuadro { caja: isize, sitio: Option<[i32; 4]> },
    Salir,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Aviso {
    Estado { id: String, segundo: f32, duracion: f32, pausa: bool, anuncio: bool, saltable: bool, boton: bool, volumen: f32 },
    Terminada(String),
    NecesitaAtencion,
    Visible(bool),
    Recuadro(bool),
    Extension { carpeta: String, vale: bool },
    Opciones(bool),
    Cerrado,
}

#[derive(Deserialize)]
struct Pagina {
    host: String,
    id: Option<String>,
    t: f32,
    d: f32,
    pausa: bool,
    anuncio: bool,
    saltable: bool,
    boton: Option<Boton>,
    fin: bool,
    #[serde(default)]
    grande: bool,
    #[serde(default)]
    salto: Option<String>,
    vol: f32,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
struct Boton {
    x: f32,
    y: f32,
    ancho: f32,
    alto: f32,
    radio: f32,
    escala: f32,
}

const VIGILANTE: &str = r#"(()=>{
  if (window.top !== window || window.__uma) return; window.__uma = { vol: 0, fin: false };
  window.addEventListener('beforeunload', e => e.stopImmediatePropagation(), true);
  const U = window.__uma, rep = () => document.querySelector('#movie_player');
  const id = () => new URLSearchParams(location.search).get('v');
  const anuncio = () => { const p = rep(); return !!document.querySelector('.ad-showing') || !!p && (p.getAdState && p.getAdState() === 1 || p.getPresentingPlayerType && p.getPresentingPlayerType() === 2); };
  const saltar = () => anuncio() ? [...document.querySelectorAll('button.ytp-skip-ad-button, button[class*=ytp-ad-skip-button]')].find(b => b.offsetParent && !b.disabled) : null;
  const boton = () => {
    const b = saltar(); if (!b) return null;
    const r = b.getBoundingClientRect(), k = devicePixelRatio, d = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
    if (r.width < 20 || r.height < 12 || r.x < 0 || r.y < 0 || r.right > innerWidth || r.bottom > innerHeight || !d || !b.contains(d)) return null;
    return { x: r.x * k, y: r.y * k, ancho: r.width * k, alto: r.height * k, radio: (parseFloat(getComputedStyle(b).borderTopLeftRadius) || 0) * k, escala: k };
  };
  document.addEventListener('click', () => setTimeout(() => contar(false), 80), true);
  window.addEventListener('wheel', e => { if (U.recuadro) e.preventDefault(); }, { capture: true, passive: false });
  const contar = fin => { const v = document.querySelector('video'); window.ipc.postMessage(JSON.stringify({
    host: location.host, id: U.mia || id(), t: v ? v.currentTime : 0, d: v && isFinite(v.duration) ? v.duration : 0,
    pausa: v ? v.paused : true, anuncio: anuncio(), saltable: !!saltar(), boton: boton(), fin, grande: !!U.grande, salto: U.salto,
    vol: (p => p && p.getVolume ? (p.isMuted() ? 0 : p.getVolume()) : -1)(rep()) })); };
  U.mia = location.pathname === '/watch' ? id() : null; U.suena = null; U.toque = -1e9;
  const callar = () => document.querySelectorAll('video').forEach(v => v.pause());
  const acabar = () => { if (anuncio() || U.fin) return; U.fin = true; callar(); contar(true); };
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
    else if (quedan < 2.5) { clearTimeout(U.alarma); U.alarma = setTimeout(vigilar, Math.max(20, (quedan - 0.3) * 1000)); }
  };
  document.addEventListener('ended', e => { if (e.target.tagName === 'VIDEO') acabar(); }, true);
  for (const e of ['timeupdate', 'play', 'playing', 'loadeddata', 'durationchange']) document.addEventListener(e, vigilar, true);
  setInterval(vigilar, 250);
  window.__uma.volumen = x => { window.__uma.vol = x; const p = document.querySelector('#movie_player');
    if (p && p.setVolume) { p.unMute(); p.setVolume(Math.round(x * 100)); } };
  U.calidad = si => { U.grande = si; const p = rep(); if (p && p.setPlaybackQualityRange) p.setPlaybackQualityRange(...(si ? ['auto'] : ['tiny', 'tiny'])); };
  setInterval(() => { contar(false); }, 500);
  let puesto = null; setInterval(() => { const p = document.querySelector('#movie_player');
    if (p && p.setVolume && puesto !== id()) { puesto = id(); window.__uma.volumen(window.__uma.vol); U.calidad(!!U.grande); } }, 300);
})();"#;

const SIN_COOKIES: &str = r#"(()=>{
  const U = window.__uma, f = [...document.forms].find(f => f.querySelector('input[name=set_eom][value=true]'));
  const b = f && f.querySelector('button, input[type=submit]');
  if (b && U && !U.rechazado) { U.rechazado = true; b.click(); }
})()"#;

struct Recuadro {
    caja: HWND,
    sitio: [i32; 4],
    antes: RECT,
    estilo: isize,
    zoom: f64,
    boton: Option<Boton>,
    puesto: bool,
}

impl Recuadro {
    fn nuevo(yo: HWND, caja: HWND, sitio: [i32; 4]) -> Self {
        let mut antes = RECT::default();
        unsafe {
            let _ = GetWindowRect(yo, &mut antes);
            let estilo = GetWindowLongPtrW(yo, GWL_EXSTYLE);
            SetWindowLongPtrW(yo, GWL_EXSTYLE, (estilo & !(WS_EX_APPWINDOW.0 as isize)) | (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) as isize);
            Self { caja, sitio, antes, estilo, zoom: 1.0, boton: None, puesto: false }
        }
    }

    fn zoom_para(&self, b: &Boton, pantalla: f64) -> f64 {
        let cabe = |sitio: i32, mide: f32| sitio as f64 / (mide as f64 / b.escala as f64 * pantalla);
        let k = cabe(self.sitio[2], b.ancho).min(cabe(self.sitio[3], b.alto));
        ((k * 50.0).floor() / 50.0).clamp(0.3, 2.0)
    }

    fn quitar_de_la_vista(&mut self, yo: HWND) {
        if std::mem::take(&mut self.puesto) {
            let _ = unsafe { ShowWindow(yo, SW_HIDE) };
            avisar(&Aviso::Recuadro(false));
        }
    }

    fn colocar(&mut self, yo: HWND, b: Boton) {
        unsafe {
            if !IsWindowVisible(self.caja).as_bool() || IsIconic(self.caja).as_bool() {
                return self.quitar_de_la_vista(yo);
            }
            let (mut fuera, mut dentro, mut sitio) = (RECT::default(), POINT::default(), POINT { x: self.sitio[0], y: self.sitio[1] });
            let _ = GetWindowRect(yo, &mut fuera);
            let _ = ClientToScreen(yo, &mut dentro);
            let _ = ClientToScreen(self.caja, &mut sitio);
            let (bx, by) = (dentro.x - fuera.left + b.x.round() as i32, dentro.y - fuera.top + b.y.round() as i32);
            let (ancho, alto) = (b.ancho.round() as i32, b.alto.round() as i32);
            if self.boton != Some(b) {
                let r = (b.radio.round() as i32 * 2).min(alto);
                SetWindowRgn(yo, Some(CreateRoundRectRgn(bx, by, bx + ancho + 1, by + alto + 1, r, r)), true);
                self.boton = Some(b);
            }
            let (x, y) = (sitio.x + self.sitio[2] - ancho - bx, sitio.y + self.sitio[3] - alto - by);
            let delante = GetWindow(self.caja, GW_HWNDPREV).ok().filter(|h| !h.is_invalid());
            let siempre = |h: HWND| GetWindowLongPtrW(h, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0;
            let mut como = SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER;
            let detras_de = match delante {
                Some(h) if h == yo => {
                    como |= SWP_NOZORDER;
                    None
                }
                Some(h) if siempre(h) == siempre(self.caja) => Some(h),
                _ => Some(HWND_TOP),
            };
            if !self.puesto || detras_de.is_some() || (x, y) != (fuera.left, fuera.top) {
                let _ = SetWindowPos(yo, detras_de, x, y, 0, 0, como);
                if !self.puesto && IsWindowVisible(yo).as_bool() {
                    self.puesto = true;
                    avisar(&Aviso::Recuadro(true));
                }
            }
        }
    }

    fn quitar(mut self, yo: HWND) {
        self.quitar_de_la_vista(yo);
        unsafe {
            SetWindowRgn(yo, None, false);
            SetWindowLongPtrW(yo, GWL_EXSTYLE, self.estilo);
            let (r, como) = (self.antes, SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED);
            let _ = SetWindowPos(yo, None, r.left, r.top, r.right - r.left, r.bottom - r.top, como);
        }
    }
}

enum Interno {
    Orden(Orden),
    Pagina(Pagina),
    Extension(String, Result<String, String>),
}

const ARGUMENTOS: &str = "--autoplay-policy=no-user-gesture-required --disable-features=msWebOOUI,msPdfOOUI \
    --disable-background-timer-throttling --disable-renderer-backgrounding --disable-backgrounding-occluded-windows \
    --disable-gpu --renderer-process-limit=1";

fn argumentos(extensiones: bool) -> String {
    if extensiones { ARGUMENTOS.into() } else { format!("{ARGUMENTOS} --disable-extensions") }
}

fn cargar_extensiones(web: &wry::WebView, en: &Path, puente: &EventLoopProxy<Interno>) -> Result<Vec<String>> {
    let perfil: ICoreWebView2Profile7 = unsafe { web.webview().cast::<ICoreWebView2_13>()?.Profile()?.cast()? };
    let carpetas: Vec<String> = carpetas_de(en);
    let sobran: Vec<String> = apuntadas(en).into_iter().filter(|x| !carpetas.contains(&x.0)).map(|x| x.1).collect();
    if !sobran.is_empty() {
        let quitar = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |_, l| {
            let Some(l) = l else { return Ok(()) };
            let mut n = 0;
            unsafe { l.Count(&mut n)? };
            for i in 0..n {
                let e = unsafe { l.GetValueAtIndex(i)? };
                if sobran.contains(&id_de(&e)?) {
                    unsafe { e.Remove(&BrowserExtensionRemoveCompletedHandler::create(Box::new(|_| Ok(()))))? };
                }
            }
            Ok(())
        }));
        unsafe { perfil.GetBrowserExtensions(&quitar)? };
    }
    for c in &carpetas {
        let (puente, nombre) = (puente.clone(), c.clone());
        let lista = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |r, e| {
            let r = r.and_then(|_| e.ok_or_else(windows::core::Error::empty)).and_then(|e| id_de(&e));
            let _ = puente.send_event(Interno::Extension(nombre, r.map_err(|e| e.message())));
            Ok(())
        }));
        unsafe { perfil.AddBrowserExtension(&HSTRING::from(en.join(c).as_path()), &lista)? };
    }
    Ok(carpetas)
}

fn id_de(e: &ICoreWebView2BrowserExtension) -> windows::core::Result<String> {
    let mut s = PWSTR::null();
    unsafe { e.Id(&mut s)? };
    Ok(take_pwstr(s))
}

fn carpetas_de(en: &Path) -> Vec<String> {
    let l = std::fs::read_dir(en).into_iter().flatten().flatten().filter(|e| e.path().join("manifest.json").exists());
    l.filter_map(|e| e.file_name().into_string().ok()).filter(|n| !n.starts_with('.')).collect()
}

fn apuntadas(en: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(en.join("puestas.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn avisar(a: &Aviso) {
    let mut s = std::io::stdout().lock();
    let _ = serde_json::to_writer(&mut s, a);
    let _ = s.write_all(b"\n").and_then(|_| s.flush());
}

pub fn ejecutar(datos: PathBuf, extensiones: PathBuf) -> Result<()> {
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
        let _ = puente.send_event(Interno::Orden(Orden::Salir));
    });

    let puente = bucle.create_proxy();
    let mut apuntadas = apuntadas(&extensiones);
    let con_extensiones = !apuntadas.is_empty() || !carpetas_de(&extensiones).is_empty();
    let mut contexto = WebContext::new(Some(datos.clone()));
    let abrir = |contexto: &mut WebContext| {
        let puente = puente.clone();
        WebViewBuilder::new_with_web_context(contexto)
        .with_initialization_script(VIGILANTE)
        .with_autoplay(true)
        .with_browser_extensions_enabled(con_extensiones)
        .with_additional_browser_args(argumentos(con_extensiones))
        .with_ipc_handler(move |m| {
            if let Ok(p) = serde_json::from_str(m.body()) {
                let _ = puente.send_event(Interno::Pagina(p));
            }
        })
        .build(&ventana)
    };
    let mut intentos = 0;
    let web = loop {
        match abrir(&mut contexto) {
            Err(_) if intentos < 25 => {
                intentos += 1;
                std::thread::sleep(Duration::from_millis(200));
            }
            r => break r?,
        }
    };
    let puente = bucle.create_proxy();
    let mut faltan = vec![];
    if con_extensiones {
        faltan = cargar_extensiones(&web, &extensiones, &puente).unwrap_or_else(|e| {
            eprintln!("extensiones: {e:#}");
            vec![]
        });
        apuntadas.retain(|c, _| faltan.contains(c));
        let _ = std::fs::write(extensiones.join("puestas.json"), serde_json::to_string(&apuntadas)?);
    }
    let hasta = Instant::now() + Duration::from_secs(5);
    let mut por_abrir: Option<String> = None;
    let mut opciones: Option<(wry::WebView, Window, WebContext)> = None;
    let mut quiere_opciones: Option<(String, String, String)> = None;
    let _ = web.set_memory_usage_level(MemoryUsageLevel::Low);

    let mut pedida: Option<(String, Instant)> = None;
    let mut volumen = 0.7f32;
    let mut avisado = false;
    let mut volumen_puesto = false;
    let mut en_puerta: Option<Instant> = None;
    let mut quiere_pausa = false;
    let mut terminada = false;
    let mut por_anuncio = false;
    let mut sin_anuncio: Option<Instant> = None;
    let yo = HWND(ventana.hwnd() as _);
    let mut recuadro: Option<Recuadro> = None;
    bucle.run(move |evento, objetivo, control| {
        *control = ControlFlow::Wait;
        let ejecutar = |js: &str| drop(web.evaluate_script(js));
        let quitar_recuadro = |r: &mut Option<Recuadro>| {
            if let Some(r) = r.take() {
                r.quitar(yo);
                let _ = web.zoom(1.0);
                ejecutar("window.__uma&&(window.__uma.recuadro=false)");
            }
        };
        match evento {
            Event::WindowEvent { event: WindowEvent::CloseRequested, window_id, .. } if window_id != ventana.id() => {
                drop(opciones.take());
                avisar(&Aviso::Opciones(false));
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                por_anuncio = false;
                ventana.set_visible(false);
                avisar(&Aviso::Visible(false));
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                if let Some(r) = &mut recuadro
                    && let Some(b) = r.boton
                {
                    r.colocar(yo, b);
                }
            }
            Event::UserEvent(Interno::Orden(o)) => match o {
                Orden::Poner(id) => {
                    if id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
                        por_abrir = Some(format!("https://music.youtube.com/watch?v={id}"));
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
                Orden::Recuadro { caja, sitio } => match (sitio, &mut recuadro) {
                    (Some(s), Some(r)) => r.sitio = s,
                    (Some(s), None) if !ventana.is_visible() => {
                        recuadro = Some(Recuadro::nuevo(yo, HWND(caja as _), s));
                        ejecutar("window.__uma&&(window.__uma.recuadro=true)");
                    }
                    (Some(_), None) => {}
                    (None, r) => quitar_recuadro(r),
                },
                Orden::VerAnuncio => {
                    quitar_recuadro(&mut recuadro);
                    por_anuncio |= !ventana.is_visible();
                    sin_anuncio = None;
                    ventana.set_visible(true);
                    ventana.set_minimized(false);
                    ventana.set_focus();
                    avisar(&Aviso::Visible(true));
                }
                Orden::Mostrar(si) => {
                    quitar_recuadro(&mut recuadro);
                    por_anuncio = false;
                    ventana.set_visible(si);
                    let _ = web.set_memory_usage_level(if si { MemoryUsageLevel::Normal } else { MemoryUsageLevel::Low });
                    if si {
                        ventana.set_minimized(false);
                        ventana.set_focus();
                    }
                    avisar(&Aviso::Visible(si));
                }
                Orden::Opciones { carpeta, pagina, titulo } => quiere_opciones = Some((carpeta, pagina, titulo)),
                Orden::Salir => *control = ControlFlow::Exit,
            },
            Event::UserEvent(Interno::Extension(carpeta, r)) => {
                faltan.retain(|c| *c != carpeta);
                let vale = match r {
                    Ok(id) => {
                        apuntadas.insert(carpeta.clone(), id);
                        let _ = std::fs::write(extensiones.join("puestas.json"), serde_json::to_string(&apuntadas).unwrap_or_default());
                        true
                    }
                    Err(e) => {
                        eprintln!("extensión {carpeta}: {e}");
                        false
                    }
                };
                avisar(&Aviso::Extension { carpeta, vale });
            }
            Event::UserEvent(Interno::Pagina(p)) => {
                sin_anuncio = if p.anuncio { None } else { sin_anuncio.or(Some(Instant::now())) };
                if por_anuncio && sin_anuncio.is_some_and(|t| t.elapsed() > Duration::from_millis(1200)) {
                    por_anuncio = false;
                    ventana.set_visible(false);
                    avisar(&Aviso::Visible(false));
                }
                match (&mut recuadro, p.boton) {
                    (Some(r), Some(b)) => {
                        let zoom = r.zoom_para(&b, ventana.scale_factor());
                        if (zoom - r.zoom).abs() > 0.03 {
                            r.zoom = zoom;
                            r.boton = None;
                            r.quitar_de_la_vista(yo);
                            let _ = web.zoom(zoom);
                        } else if (b.escala as f64 - zoom * ventana.scale_factor()).abs() < 0.05 {
                            r.colocar(yo, b);
                        }
                    }
                    (r, _) => quitar_recuadro(r),
                }
                let a_la_vista = ventana.is_visible() && recuadro.is_none();
                if p.grande != a_la_vista {
                    ejecutar(&format!("window.__uma&&window.__uma.calidad({a_la_vista})"));
                }
                let cookies = p.host.starts_with("consent.");
                if cookies && !a_la_vista {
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
                    let distinto = p.vol >= 0.0 && (p.vol - (volumen * 100.0).round()).abs() > 1.0;
                    if distinto && (!volumen_puesto || !a_la_vista) {
                        ejecutar(&format!("window.__uma&&window.__uma.volumen({volumen})"));
                    } else if p.vol >= 0.0 {
                        volumen_puesto = true;
                    }
                    avisar(&Aviso::Estado { id: id.clone(), segundo: p.t, duracion: p.d, pausa: p.pausa, anuncio: p.anuncio, saltable: p.saltable, boton: p.boton.is_some(), volumen: p.vol });
                }
                let parado = p.pausa && p.t < 0.1 && !quiere_pausa && !terminada && desde.elapsed() > Duration::from_secs(12);
                let puerta = cookies || p.host.starts_with("accounts.");
                en_puerta = if puerta { en_puerta.or(Some(Instant::now())) } else { None };
                let espera = en_puerta.is_some_and(|t| t.elapsed() > Duration::from_millis(if cookies { 8000 } else { 1500 }));
                if !avisado && (parado && !puerta || espera) {
                    avisado = true;
                    quitar_recuadro(&mut recuadro);
                    eprintln!("YouTube Music pide atención en {} (segundo {})", p.host, p.t);
                    ventana.set_visible(true);
                    ventana.set_focus();
                    avisar(&Aviso::NecesitaAtencion);
                    avisar(&Aviso::Visible(true));
                }
            }
            _ => {}
        }
        if faltan.is_empty() || Instant::now() >= hasta {
            if let Some(u) = por_abrir.take() {
                let _ = web.load_url(&u);
                if let Some(p) = &mut pedida {
                    p.1 = Instant::now();
                }
            }
            if let Some((carpeta, pagina, titulo)) = quiere_opciones.take()
                && let Some(id) = apuntadas.get(&carpeta)
            {
                let mut suyo = WebContext::new(Some(datos.clone()));
                let v = WindowBuilder::new().with_title(titulo).with_inner_size(LogicalSize::new(900.0, 700.0)).build(objetivo);
                let r = v.map_err(anyhow::Error::from).and_then(|v| {
                    let w = WebViewBuilder::new_with_web_context(&mut suyo)
                        .with_browser_extensions_enabled(true)
                        .with_additional_browser_args(argumentos(true))
                        .with_url(format!("chrome-extension://{id}/{pagina}"))
                        .build(&v)?;
                    Ok((w, v, suyo))
                });
                match r {
                    Ok(x) => {
                        x.1.set_focus();
                        drop(opciones.take());
                        opciones = Some(x);
                        avisar(&Aviso::Opciones(true));
                    }
                    Err(e) => eprintln!("opciones de {carpeta}: {e:#}"),
                }
            }
        } else if (por_abrir.is_some() || quiere_opciones.is_some()) && *control == ControlFlow::Wait {
            *control = ControlFlow::WaitUntil(hasta);
        }
        if recuadro.is_some() && *control == ControlFlow::Wait {
            *control = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(30));
        }
    });
}
