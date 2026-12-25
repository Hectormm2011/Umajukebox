//! El asistente de la versión instalada: la primera vez prepara la caja y las listas de personajes, bailes y
//! canciones con la copia de Umamusume que haya en el ordenador, usando el extractor que va en `extractor/`.

use crate::{cancion::{Guardado, Idioma}, letrero::letras_de_egui};
use egui::{Align2, Color32, CornerRadius, FontId, Rect, RichText, Stroke, vec2};
use std::{
    io::Read,
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
};
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    },
};

const VERDE: Color32 = Color32::from_rgb(110, 198, 14);
const MARRON: Color32 = Color32::from_rgb(116, 62, 18);
const SIN_CONSOLA: u32 = 0x0800_0000;

pub fn hay_extractor(base: &Path) -> bool {
    base.join("extractor/extraer_modelos.py").exists()
}

/// El extractor con su Python: el del instalador o, donde está el código, el de `.venv`.
pub fn extractor(base: &Path) -> Option<Command> {
    let d = base.join("extractor");
    let (python, d) = if hay_extractor(base) { (d.join("python.exe"), d) } else { (base.join(".venv/Scripts/python.exe"), base.into()) };
    let guion = d.join("extraer_modelos.py");
    if !python.exists() || !guion.exists() {
        return None;
    }
    let mut c = Command::new(python);
    // -u: sin guardar el texto, para ver el avance; -B: sin dejar archivos suyos por ahí.
    c.args(["-u", "-B"]).arg(guion).current_dir(d).creation_flags(SIN_CONSOLA);
    Some(c)
}

/// Se escribe al terminar. Cambia de número cuando las versiones nuevas preparan los datos de otra manera.
const LISTO: &str = "2";

fn ajustes(base: &Path) -> PathBuf {
    base.join("datos/umajukebox.json")
}

/// Si ya se ha usado: entonces el idioma no se pregunta.
pub fn estrenada(base: &Path) -> bool {
    ajustes(base).exists()
}

fn listo(base: &Path) -> PathBuf {
    base.join("modelos/listo")
}

pub fn esta_listo(base: &Path) -> bool {
    std::fs::read_to_string(listo(base)).is_ok_and(|s| s == LISTO)
}

fn terminar(base: &Path) {
    // Lo guardado puede ser de antes de actualizar el juego.
    let _ = std::fs::remove_dir_all(crate::despensa::cache(base));
    if hay_extractor(base) {
        quitar_lo_antiguo(base);
        let _ = std::fs::write(listo(base), LISTO);
    }
}

/// Las primeras versiones sacaban todos los personajes y las canciones: 3 GB que ya no hacen falta. Lo hace el
/// instalador al actualizar, y el asistente por si acaso.
pub fn quitar_lo_antiguo(base: &Path) {
    if !hay_extractor(base) {
        return; // no es una copia instalada
    }
    let m = base.join("modelos");
    for j in ["global", "jp"] {
        for d in ["chibis", "trajes", "normales"] {
            let _ = std::fs::remove_dir_all(m.join(j).join("jukebox").join(d));
        }
    }
    let _ = std::fs::remove_dir_all(m.join("musica"));
}

fn se_puede_abrir(base: &Path) -> bool {
    ["global", "jp"].iter().any(|j| base.join("modelos").join(j).join("jukebox/datos.json").exists())
}

/// Al desinstalar: quita lo que sacó el asistente. El historial (`datos/`) se queda.
pub fn limpiar(base: &Path) {
    if !hay_extractor(base) {
        return; // no es una copia instalada
    }
    let m = base.join("modelos");
    for d in ["global/jukebox", "jp/jukebox", "musica", "cache"] {
        let _ = std::fs::remove_dir_all(m.join(d));
    }
    for d in ["global", "jp"] {
        for e in std::fs::read_dir(m.join(d)).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with("informe_") {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let _ = std::fs::remove_dir(m.join(d));
    }
    let _ = std::fs::remove_file(listo(base));
    let _ = std::fs::remove_file(m.join("icono.ico"));
    let _ = std::fs::remove_dir(m);
}

/// Al cerrarse, Windows acaba también con el extractor y con todo lo que haya abierto.
pub struct Grupo(HANDLE);

// Solo se guarda para cerrarlo.
unsafe impl Send for Grupo {}

impl Grupo {
    pub fn con(hijo: &Child) -> Option<Self> {
        let g = Self::nuevo()?;
        unsafe { AssignProcessToJobObject(g.0, HANDLE(hijo.as_raw_handle())) }.ok()?;
        Some(g)
    }

    fn nuevo() -> Option<Self> {
        unsafe {
            let g = CreateJobObjectW(None, None).ok()?;
            let mut i = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            i.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(g, JobObjectExtendedLimitInformation, &i as *const _ as _, size_of_val(&i) as u32).ok()?;
            Some(Self(g))
        }
    }
}

impl Drop for Grupo {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

enum Paso {
    Idioma,
    Inicio,
    Trabajando,
    SinJuego,
    Fallo(String),
    Hecho,
}

enum Noticia {
    Linea(String),
    Fin(Option<i32>),
}

struct Asistente {
    base: PathBuf,
    idioma: Idioma,
    paso: Paso,
    noticias: Option<mpsc::Receiver<Noticia>>,
    grupo: Option<Grupo>,
    carpeta: Option<PathBuf>,
    /// (fase, cuántas hay, su nombre)
    fase: (f32, f32, String),
    hecho: f32,
    faltan: u32,
    ultimas: Vec<String>,
    abrir_luego: bool,
    /// Para pruebas: empieza y sigue sin que nadie pulse nada.
    solo: bool,
}

pub fn ejecutar(base: PathBuf, solo: bool) -> Result<(), String> {
    let opciones = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("Umajukebox").with_inner_size([520.0, 400.0]).with_resizable(false),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let crear = move |cc: &eframe::CreationContext| {
        cc.egui_ctx.set_fonts(letras_de_egui());
        cc.egui_ctx.set_theme(egui::Theme::Light);
        let nueva = !estrenada(&base) && !solo;
        Ok(Box::new(Asistente {
            idioma: if nueva { Idioma::de_windows() } else { Guardado::leer(&ajustes(&base)).idioma },
            paso: if nueva { Paso::Idioma } else { Paso::Inicio },
            base,
            noticias: None,
            grupo: None,
            carpeta: None,
            fase: (0.0, 1.0, String::new()),
            hecho: 0.0,
            faltan: 0,
            ultimas: vec![],
            abrir_luego: false,
            solo,
        }) as Box<dyn eframe::App>)
    };
    eframe::run_native("Umajukebox", opciones, Box::new(crear)).map_err(|e| format!("No se pudo abrir la ventana: {e}"))
}

impl Asistente {
    fn t(&self, es: &'static str, en: &'static str) -> &'static str {
        match self.idioma {
            Idioma::Espanol => es,
            Idioma::Ingles => en,
            Idioma::Japones => crate::idiomas::en_japones(en),
        }
    }

    fn elegir_idioma(&mut self, i: Idioma, ctx: &egui::Context) {
        self.idioma = i;
        if let Err(e) = (Guardado { idioma: i, ..Default::default() }).escribir(&ajustes(&self.base)) {
            return self.paso = Paso::Fallo(format!("{e:#}"));
        }
        self.paso = Paso::Inicio;
        if esta_listo(&self.base) {
            self.abrir(ctx);
        }
    }

    fn empezar(&mut self, ctx: &egui::Context) {
        self.ultimas.clear();
        (self.hecho, self.faltan, self.fase) = (0.0, 0, (0.0, 1.0, String::new()));
        let Some(mut c) = extractor(&self.base) else { return self.paso = Paso::Fallo("extraer_modelos.py".into()) };
        c.args(["--para-la-app", "--salida"]).arg(self.base.join("modelos"));
        if let Some(j) = &self.carpeta {
            c.arg("--datos").arg(j);
        }
        let hijo = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
        let mut hijo = match hijo {
            Ok(h) => h,
            Err(e) => return self.paso = Paso::Fallo(e.to_string()),
        };
        self.grupo = Grupo::con(&hijo);
        let (tx, rx) = mpsc::channel();
        let (salida, errores) = (hijo.stdout.take(), hijo.stderr.take());
        let (t2, c2) = (tx.clone(), ctx.clone());
        let de_errores = std::thread::spawn(move || errores.map(|e| leer_lineas(e, &t2, &c2)));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            salida.map(|s| leer_lineas(s, &tx, &ctx));
            let _ = de_errores.join();
            let codigo = hijo.wait().ok().and_then(|s| s.code());
            let _ = tx.send(Noticia::Fin(codigo));
            ctx.request_repaint();
        });
        self.noticias = Some(rx);
        self.paso = Paso::Trabajando;
    }

    fn atender(&mut self, ctx: &egui::Context) {
        while let Some(n) = self.noticias.as_ref().and_then(|r| r.try_recv().ok()) {
            match n {
                Noticia::Linea(l) => self.linea(&l),
                Noticia::Fin(codigo) => {
                    (self.noticias, self.grupo) = (None, None);
                    self.paso = match codigo {
                        Some(0) => {
                            terminar(&self.base);
                            Paso::Hecho
                        }
                        Some(3) => Paso::SinJuego,
                        _ => Paso::Fallo(self.ultimas.join("\n")),
                    };
                    if self.solo {
                        println!("asistente: código {codigo:?}, faltan {} canciones\n{}", self.faltan, self.ultimas.join("\n"));
                    }
                    // Sin nada que contar, directo a la app.
                    if matches!(self.paso, Paso::Hecho) && self.faltan == 0 {
                        self.abrir(ctx);
                    }
                }
            }
        }
    }

    fn linea(&mut self, l: &str) {
        let mut trozos = l.split_whitespace();
        match trozos.next() {
            Some("@fase") => {
                let mut n = || trozos.next().and_then(|x| x.parse().ok()).unwrap_or(1.0);
                let (i, de) = (n(), n());
                self.fase = (i, de, trozos.next().unwrap_or_default().into());
                self.hecho = 0.0;
            }
            Some("@faltan") => self.faltan = trozos.next().and_then(|x| x.parse().ok()).unwrap_or(0),
            Some(x) if x.starts_with('@') => {}
            Some(x) => {
                if let Some((a, b)) = x.split_once('/')
                    && let (Ok(a), Ok(b)) = (a.parse::<f32>(), b.parse::<f32>())
                {
                    self.hecho = (a / b.max(1.0)).clamp(0.0, 1.0);
                    return;
                }
                self.ultimas.push(l.trim().chars().take(200).collect());
                if self.ultimas.len() > 4 {
                    self.ultimas.remove(0);
                }
            }
            None => {}
        }
    }

    fn abrir(&mut self, ctx: &egui::Context) {
        self.abrir_luego = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

/// El avance se escribe con retornos de carro, sin saltos de línea.
fn leer_lineas(mut de: impl Read, a: &mpsc::Sender<Noticia>, ctx: &egui::Context) {
    let (mut trozo, mut linea) = ([0u8; 4096], vec![]);
    while let Ok(n @ 1..) = de.read(&mut trozo) {
        for &b in &trozo[..n] {
            if b == b'\r' || b == b'\n' {
                if !linea.is_empty() {
                    let _ = a.send(Noticia::Linea(String::from_utf8_lossy(&linea).into_owned()));
                    linea.clear();
                }
            } else {
                linea.push(b);
            }
        }
        ctx.request_repaint();
    }
    if !linea.is_empty() {
        let _ = a.send(Noticia::Linea(String::from_utf8_lossy(&linea).into_owned()));
    }
}

impl eframe::App for Asistente {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [1.0; 4]
    }

    fn on_exit(&mut self, _: Option<&glow::Context>) {
        self.grupo = None;
        if self.abrir_luego
            && let Ok(e) = std::env::current_exe()
        {
            let mut c = Command::new(e);
            c.arg("--igualmente");
            if self.solo {
                c.args(std::env::args_os().skip(1).filter(|a| a != "--preparar" && a != "--solo"));
            }
            let _ = c.spawn();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.atender(&ctx);
        // Quien actualiza ya pasó por aquí: no hace falta preguntarle.
        if matches!(self.paso, Paso::Inicio) && (self.solo || se_puede_abrir(&self.base)) {
            self.empezar(&ctx);
        }
        let zona = ui.max_rect();
        let arriba = Rect::from_min_size(zona.min, vec2(zona.width(), 58.0));
        ui.painter().rect_filled(zona, 0.0, Color32::from_rgb(250, 250, 250));
        ui.painter().rect_filled(arriba, 0.0, VERDE);
        ui.painter().text(arriba.center(), Align2::CENTER_CENTER, "Umajukebox", FontId::proportional(27.0), Color32::WHITE);
        let dentro = Rect::from_min_max(arriba.left_bottom() + vec2(34.0, 24.0), zona.max - vec2(34.0, 24.0));
        let mut elegido = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(dentro), |ui| {
            ui.visuals_mut().override_text_color = Some(MARRON);
            ui.spacing_mut().item_spacing.y = 12.0;
            let texto = |ui: &mut egui::Ui, s: &str| ui.label(RichText::new(s).size(16.0));
            let titulo = |ui: &mut egui::Ui, s: &str| ui.label(RichText::new(s).size(20.0));
            match &self.paso {
                Paso::Idioma => {
                    ui.vertical_centered(|ui| {
                        titulo(ui, "Idioma · Language · 言語");
                        ui.add_space(14.0);
                        // El de Windows, en verde.
                        for (i, s) in [(Idioma::Espanol, "Español"), (Idioma::Ingles, "English"), (Idioma::Japones, "日本語")] {
                            let (fondo, letra) = if i == self.idioma { (VERDE, Color32::WHITE) } else { (Color32::WHITE, MARRON) };
                            let b = egui::Button::new(RichText::new(s).size(20.0).color(letra))
                                .fill(fondo)
                                .stroke(Stroke::new(1.5, Color32::from_rgb(150, 140, 150)))
                                .corner_radius(10)
                                .min_size(vec2(260.0, 54.0));
                            if ui.add(b).clicked() {
                                elegido = Some(i);
                            }
                        }
                    });
                }
                Paso::Inicio => {
                    titulo(ui, self.t("¡Falta un paso!", "One more step!"));
                    texto(ui, self.t(
                        "Los personajes, los bailes y las canciones se leen de tu copia de Umamusume (la de Steam, Global o Japón), así que tiene que seguir instalada. Solo leo el juego, no cambio nada.",
                        "Characters, dances and songs are read from your copy of Umamusume (Steam, Global or Japan), so keep it installed. The game is only read, never changed.",
                    ));
                    texto(ui, self.t("Solo hay que prepararlo una vez.", "This only has to be set up once."));
                }
                Paso::Trabajando => {
                    let (i, de, cual) = &self.fase;
                    titulo(ui, self.t("Preparando la caja de música…", "Setting up the jukebox…"));
                    texto(ui, match cual.as_str() {
                        "global" => self.t("Personajes y bailes (Global)", "Characters and dances (Global)"),
                        "jp" => self.t("Personajes y bailes (Japón)", "Characters and dances (Japan)"),
                        _ => self.t("Buscando el juego", "Looking for the game"),
                    });
                    let k = (i + self.hecho) / de.max(1.0);
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, CornerRadius::same(12), Color32::from_rgb(222, 218, 214));
                    ui.painter().rect_filled(r.with_max_x(r.left() + (r.width() * k).max(24.0)), CornerRadius::same(12), VERDE);
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, format!("{:.0}%", k * 100.0), FontId::proportional(15.0), MARRON);
                    texto(ui, self.t("Si cierras la ventana, la próxima vez sigue por donde iba.", "If you close this window, it will continue from here next time."));
                    ctx.request_repaint_after(std::time::Duration::from_millis(200));
                }
                Paso::SinJuego => {
                    titulo(ui, self.t("No encuentro Umamusume", "Umamusume not found"));
                    texto(ui, self.t(
                        "Hace falta tener instalado Umamusume: Pretty Derby de Steam y haberlo abierto al menos una vez para que descargue sus datos.",
                        "You need Umamusume: Pretty Derby from Steam, opened at least once so it can download its data.",
                    ));
                    texto(ui, self.t("Si lo tienes en otro sitio, elige su carpeta.", "If it's somewhere else, choose its folder."));
                }
                Paso::Fallo(por_que) => {
                    titulo(ui, self.t("Algo no ha salido bien", "Something went wrong"));
                    egui::ScrollArea::vertical().max_height(130.0).show(ui, |ui| texto(ui, por_que));
                }
                Paso::Hecho => {
                    titulo(ui, self.t("¡Listo!", "Done!"));
                    texto(ui, &match self.idioma {
                        Idioma::Espanol => format!("Faltan {} canciones porque tu juego aún no las ha descargado. Cuando las tenga: Menú → Buscar novedades en el juego.", self.faltan),
                        Idioma::Ingles => format!("{} songs are missing because your game hasn't downloaded them yet. Once it has, use Menu → Look for new content.", self.faltan),
                        Idioma::Japones => format!("{}曲はまだゲームにダウンロードされていないため、抽出できませんでした。ダウンロード後に「メニュー → ゲームの新着を探す」を押してください。", self.faltan),
                    });
                }
            }
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                ui.horizontal(|ui| {
                    let boton = |ui: &mut egui::Ui, s: &str, fuerte: bool| {
                        let (fondo, letra) = if fuerte { (VERDE, Color32::WHITE) } else { (Color32::WHITE, MARRON) };
                        ui.add(
                            egui::Button::new(RichText::new(s).size(18.0).color(letra))
                                .fill(fondo)
                                .stroke(Stroke::new(1.5, Color32::from_rgb(150, 140, 150)))
                                .corner_radius(10)
                                .min_size(vec2(170.0, 44.0)),
                        )
                        .clicked()
                    };
                    match self.paso {
                        Paso::Inicio => {
                            if boton(ui, self.t("Empezar", "Start"), true) {
                                self.empezar(&ctx);
                            }
                        }
                        Paso::Idioma | Paso::Trabajando => {}
                        Paso::Hecho => {
                            if boton(ui, self.t("Abrir", "Open"), true) {
                                self.abrir(&ctx);
                            }
                        }
                        Paso::SinJuego | Paso::Fallo(_) => {
                            if boton(ui, self.t("Reintentar", "Try again"), true) {
                                self.empezar(&ctx);
                            } else if matches!(self.paso, Paso::SinJuego) && boton(ui, self.t("Elegir carpeta", "Choose folder"), false) {
                                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                                    self.carpeta = Some(d);
                                    self.empezar(&ctx);
                                }
                            } else if se_puede_abrir(&self.base) && boton(ui, self.t("Abrir igualmente", "Open anyway"), false) {
                                self.abrir(&ctx);
                            }
                        }
                    }
                });
            });
        });
        if let Some(i) = elegido {
            self.elegir_idioma(i, &ctx);
        }
    }
}
