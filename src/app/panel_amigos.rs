//! El apartado de Amigos: tu ID, los que has añadido y lo que os mandáis.

use super::{App, pantalla::{BLANCO, GRIS}};
use crate::{
    amigos::{self, Carta, Compartida, Estado, Novedad, bonito},
    cancion::{Cancion, Playlist},
    dibujo::{Lienzo, MARRON, VERDE},
};
use egui::{Ui, vec2};
use std::sync::atomic::Ordering;

/// La de que una canción que se pone le llegue a cada amigo. No se dice en ninguna parte de la app.
const PROBABILIDAD: f64 = 0.3;

/// Lo que se está haciendo en el panel.
#[derive(Default)]
pub(super) struct Escribiendo {
    pub(super) nombre: String,
    pub(super) id: String,
    /// A quién se le va a mandar una playlist.
    pub(super) para: Option<String>,
    quitar: Option<String>,
}

fn caja<'a>(l: &Lienzo, s: &'a mut String, pista: &'a str, ancho: f32) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(s).hint_text(pista).desired_width(ancho * l.esc).margin(vec2(16.0, 11.0) * l.esc)
}

impl App {
    fn guardar_amigos(&mut self) {
        if let Err(e) = self.amigos.escribir(&self.en.join("amigos.json")) {
            self.avisar(format!("{}: {e}", self.t("No he podido guardar", "Couldn't save")));
        }
    }

    /// Empieza a escuchar el buzón, o lo deja, según esté.
    pub(super) fn conectar_amigos(&mut self) {
        self.amigos_turno.fetch_add(1, Ordering::Relaxed);
        let Some((buzon, desde)) = self.amigos.buzon().filter(|_| self.amigos.conectado) else { return };
        let (tx, ctx) = (self.mandar_cambio.clone(), self.ctx.clone());
        amigos::escuchar(buzon, desde, self.amigos_turno.clone(), move |id, texto| {
            let _ = tx.send(Box::new(move |a: &mut App| a.llega_de_un_amigo(&id, &texto)));
            ctx.request_repaint();
        });
        let cartas = self.amigos.insistir();
        self.echar(cartas, |_| {});
    }

    fn echar(&mut self, cartas: Vec<Carta>, luego: impl FnOnce(&mut App) + Send + 'static) {
        self.guardar_amigos();
        if cartas.is_empty() {
            return luego(self);
        }
        self.aparte(
            move || amigos::mandar(cartas),
            |a, r| match r {
                Ok(()) => luego(a),
                Err(e) => a.avisar(format!("{e:#}")),
            },
        );
    }

    pub(super) fn nombre_de_amigo(&self, id: &str) -> String {
        self.amigos.de(id).map_or_else(|| bonito(id), |a| if a.nombre.is_empty() { bonito(id) } else { a.nombre.clone() })
    }

    fn llega_de_un_amigo(&mut self, id: &str, texto: &str) {
        let (novedad, cartas) = self.amigos.recibir(id, texto);
        self.echar(cartas, |_| {});
        match novedad {
            None => {}
            Some(Novedad::Pide(n)) => self.avisar(format!("{n} {}", self.t("quiere ser tu amigo: Menú → Amigos", "wants to be your friend: Menu → Friends"))),
            Some(Novedad::YaAmigos(n)) => self.avisar(format!("{} {n}", self.t("Ya sois amigos:", "You're now friends:"))),
            Some(Novedad::Playlist { de, nombre }) => {
                let n = self.nombre_de_amigo(&de);
                self.avisar(format!("{n} {}: {nombre}", self.t("te manda una playlist", "sent you a playlist")));
            }
            Some(Novedad::Cancion { de, cancion }) => {
                if !self.guardado.peticiones_ajenas {
                    return;
                }
                let Some(mut c) = self.cancion_compartida(&cancion) else { return };
                let n = self.nombre_de_amigo(&de);
                c.de = Some(n.clone());
                self.avisar(format!("{n} {}: {}", self.t("te pide", "requested"), c.titulo));
                // Con la caja parada no se pone a sonar sola: espera en la cola.
                self.guardado.cola.push(c);
                self.cambiado();
                if self.ajena && self.actual.is_some() {
                    self.siguiente(); // lo que sonaba era del historial, por no estar en silencio
                }
            }
        }
    }

    /// Las del juego están en el PC de cada uno, con su propio título.
    fn cancion_compartida(&mut self, c: &Compartida) -> Option<Cancion> {
        match c.del_juego() {
            Some(id) => {
                let i = self.datos.canciones.iter().position(|x| x.id == id)?;
                // Si su juego la tiene y el de aquí aún no, no se dice nada.
                let ruta = self.base.join("modelos/musica").join(format!("{id}.ogg"));
                (ruta.exists() || self.audio_del_juego(&ruta).is_some()).then(|| self.cancion_del_juego(i))?
            }
            None => c.cancion(),
        }
    }

    /// Se acaba de poner una canción: a lo mejor les llega.
    pub(super) fn contar_a_los_amigos(&mut self, c: &Cancion) {
        // Las que han mandado ellos no vuelven a salir, o no se acabaría nunca.
        if !self.amigos.compartir || !self.amigos.conectado || c.de.is_some() {
            return;
        }
        let ids: Vec<String> = self.amigos.lista.iter().filter(|a| a.estado == Estado::Amigo && rand::random_bool(PROBABILIDAD)).map(|a| a.id.clone()).collect();
        self.mandar_cancion_a(&ids, c);
    }

    pub(super) fn mandar_cancion_a(&mut self, ids: &[String], c: &Cancion) {
        let cartas: Vec<Carta> = ids.iter().filter_map(|id| self.amigos.mandar_cancion(id, c)).collect();
        // Si no sale, no pasa nada: no se molesta.
        std::thread::spawn(move || amigos::mandar(cartas).map_err(|e| eprintln!("amigos: {e:#}")));
    }

    pub(super) fn mandar_playlist_a(&mut self, id: &str, cual: usize) {
        let Some(p) = self.guardado.playlists.get(cual).cloned() else { return };
        match self.amigos.mandar_playlist(id, &p) {
            Ok((cartas, n)) => {
                let s = format!("{} {}: {} ({n}/{})", self.t("Enviada a", "Sent to"), self.nombre_de_amigo(id), p.nombre, p.canciones.len());
                self.echar(cartas, move |a| a.avisar(s));
            }
            Err(e) => self.avisar(format!("{e:#}")),
        }
    }

    pub(super) fn quedarse_playlist(&mut self, i: usize) {
        if i >= self.amigos.recibidas.len() {
            return;
        }
        let r = self.amigos.recibidas.remove(i);
        let canciones: Vec<Cancion> = r.canciones.iter().filter_map(|c| match c.del_juego() {
            // Aunque el juego aún no la haya bajado, que esté en la lista.
            Some(id) => self.cancion_compartida(c).or_else(|| {
                let x = self.datos.canciones.iter().find(|x| x.id == id)?;
                Some(Cancion {
                    fuente: super::Fuente::Archivo(self.base.join("modelos/musica").join(format!("{id}.ogg"))),
                    titulo: self.del_juego(&x.titulo_en, &x.titulo_jp).into(),
                    artista: String::new(),
                    album: "Umamusume: Pretty Derby".into(),
                    duracion: 0.0,
                    portada: Some(self.portada_juego(id)),
                    de: None,
                })
            }),
            None => c.cancion(),
        }).collect();
        self.guardar_amigos();
        let (n, nombre) = (canciones.len(), r.nombre.clone());
        self.guardar_playlist(Playlist { nombre: r.nombre, canciones, ..Default::default() });
        self.avisar(format!("{}: {nombre} ({n}/{})", self.t("Guardada en Playlists", "Saved to Playlists"), r.canciones.len()));
    }

    pub(super) fn pedir_amistad(&mut self, id: &str) {
        match self.amigos.pedir(id) {
            Ok(cartas) => {
                self.escribiendo.id.clear();
                self.echar(cartas, |a| a.avisar(a.t("Petición enviada: cuando acepte, seréis amigos", "Request sent: you'll be friends once they accept")));
            }
            Err(e) => self.avisar(format!("{e:#}")),
        }
    }

    pub(super) fn aceptar_amistad(&mut self, id: &str) {
        match self.amigos.aceptar(id) {
            Ok(cartas) => {
                let n = self.nombre_de_amigo(id);
                self.echar(cartas, move |a| a.avisar(format!("{} {n}", a.t("Ya sois amigos:", "You're now friends:"))));
            }
            Err(e) => self.avisar(format!("{e:#}")),
        }
    }

    /// Cuántas cosas hay esperando a que se les conteste.
    pub(super) fn pendientes_de_amigos(&self) -> usize {
        self.amigos.recibidas.len() + self.amigos.lista.iter().filter(|a| a.estado == Estado::MeLoPide).count()
    }

    pub(super) fn crear_id(&mut self) {
        let nombre = std::mem::take(&mut self.escribiendo.nombre);
        self.amigos.empezar(&nombre);
        self.guardar_amigos();
        self.conectar_amigos();
    }

    pub(super) fn panel_amigos(&mut self, ui: &mut Ui, l: &Lienzo) {
        let nota = |ui: &mut Ui, s: &str| {
            ui.add(egui::Label::new(egui::RichText::new(s).size(27.0 * l.esc).color(GRIS)).wrap());
        };
        let verde = |s: &str| egui::Button::new(egui::RichText::new(s.to_owned()).color(BLANCO)).fill(VERDE);
        if self.amigos.id().is_empty() {
            ui.label(self.t("Añade a tus amigos para mandaros playlists y peticiones.", "Add your friends to send each other playlists and requests."));
            ui.label(self.t("¿Con qué nombre te verán?", "What name should they see?"));
            ui.horizontal(|ui| {
                let pista = self.t("Tu nombre o apodo", "Your name or nickname");
                ui.add(caja(l, &mut self.escribiendo.nombre, pista, 560.0));
                if ui.add_enabled(!self.escribiendo.nombre.trim().is_empty(), verde(self.t("Crear mi ID", "Create my ID"))).clicked() {
                    self.crear_id();
                }
            });
            nota(ui, self.t(
                "Los mensajes pasan por ntfy.sh, un servicio gratuito y sin cuentas, y van cifrados: solo los podéis leer tú y tu amigo. Hasta que no crees tu ID, la app no se conecta.",
                "Messages go through ntfy.sh, a free service with no accounts, and they're encrypted: only you and your friend can read them. The app won't connect until you create your ID.",
            ));
            return;
        }
        let mut hacer: Option<Box<dyn FnOnce(&mut App)>> = None;
        ui.horizontal(|ui| {
            let id = bonito(&self.amigos.id());
            ui.label(self.t("Tu ID", "Your ID"));
            ui.add(egui::Label::new(egui::RichText::new(&id).color(VERDE)).selectable(true));
            if ui.button(self.t("Copiar", "Copy")).clicked() {
                ui.ctx().copy_text(id);
                hacer = Some(Box::new(|a| a.avisar(a.t("Copiado: pásaselo a tu amigo", "Copied: send it to your friend"))));
            }
        });
        ui.horizontal(|ui| {
            let pista = self.t("El ID de tu amigo", "Your friend's ID");
            let r = ui.add(caja(l, &mut self.escribiendo.id, pista, 640.0));
            let intro = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.add(verde(self.t("Añadir", "Add"))).clicked() || intro && !self.escribiendo.id.is_empty() {
                let id = self.escribiendo.id.clone();
                hacer = Some(Box::new(move |a| a.pedir_amistad(&id)));
            }
        });
        let s = self.t("Que a veces les llegue lo que pongo", "Sometimes send them what I play");
        if ui.checkbox(&mut self.amigos.compartir, s).changed() {
            hacer = Some(Box::new(|a| a.guardar_amigos()));
        }
        let mut suyas = self.guardado.peticiones_ajenas;
        if ui.checkbox(&mut suyas, self.t("Recibir las suyas («Peticiones de las demás»)", "Receive theirs (“Other listeners' requests”)")).changed() {
            self.guardado.peticiones_ajenas = suyas;
            self.cambiado();
        }
        let s = self.t("Conectado", "Connected");
        if ui.checkbox(&mut self.amigos.conectado, s).changed() {
            hacer = Some(Box::new(|a| {
                a.guardar_amigos();
                a.conectar_amigos();
            }));
        }
        ui.separator();
        egui::ScrollArea::vertical().id_salt("amigos").auto_shrink(false).show(ui, |ui| {
            for (i, r) in self.amigos.recibidas.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(egui::RichText::new(format!("♪ {} · {} ({})", self.nombre_de_amigo(&r.de), r.nombre, r.canciones.len())).color(MARRON)).truncate());
                });
                ui.horizontal(|ui| {
                    if ui.add(verde(self.t("Guardar playlist", "Save playlist"))).clicked() {
                        hacer = Some(Box::new(move |a| a.quedarse_playlist(i)));
                    }
                    if ui.button(self.t("Descartar", "Discard")).clicked() {
                        hacer = Some(Box::new(move |a| {
                            a.amigos.recibidas.remove(i);
                            a.guardar_amigos();
                        }));
                    }
                });
            }
            for a in &self.amigos.lista {
                let id = a.id.clone();
                ui.horizontal(|ui| {
                    ui.label(self.nombre_de_amigo(&a.id));
                    match a.estado {
                        Estado::MeLoPide => {
                            ui.label(self.t("quiere ser tu amigo", "wants to be your friend"));
                            let otro = id.clone();
                            if ui.add(verde(self.t("Aceptar", "Accept"))).clicked() {
                                hacer = Some(Box::new(move |a| a.aceptar_amistad(&otro)));
                            }
                        }
                        Estado::Pedido => {
                            ui.label(egui::RichText::new(self.t("aún no ha contestado", "hasn't answered yet")).color(GRIS));
                        }
                        Estado::Amigo => {
                            let abierto = self.escribiendo.para.as_ref() == Some(&id);
                            let otro = id.clone();
                            if ui.add(egui::Button::new(self.t("Mandar playlist", "Send playlist")).selected(abierto)).clicked() {
                                hacer = Some(Box::new(move |a| a.escribiendo.para = (!abierto).then_some(otro)));
                            }
                        }
                    }
                    let seguro = self.escribiendo.quitar.as_ref() == Some(&id);
                    let s = if seguro {
                        self.t("¿Seguro?", "Sure?")
                    } else if a.estado == Estado::MeLoPide {
                        self.t("Rechazar", "Decline")
                    } else {
                        self.t("Quitar", "Remove")
                    };
                    let otro = id.clone();
                    if ui.button(s).clicked() {
                        hacer = Some(Box::new(move |a| {
                            if !seguro {
                                a.escribiendo.quitar = Some(otro);
                                return;
                            }
                            let cartas = a.amigos.quitar(&otro);
                            a.echar(cartas, |_| {});
                        }));
                    }
                });
                if self.escribiendo.para.as_ref() == Some(&id) && a.estado == Estado::Amigo {
                    if self.guardado.playlists.is_empty() {
                        nota(ui, self.t("Todavía no tienes playlists: hazlas en Pedir canción → Playlists.", "You don't have playlists yet: make them in Request Song → Playlists."));
                    }
                    ui.horizontal_wrapped(|ui| {
                        for (i, p) in self.guardado.playlists.iter().enumerate() {
                            let otro = id.clone();
                            if ui.button(format!("♪ {} ({})", p.nombre, p.canciones.len())).clicked() {
                                hacer = Some(Box::new(move |a| {
                                    a.escribiendo.para = None;
                                    a.mandar_playlist_a(&otro, i);
                                }));
                            }
                        }
                    });
                }
            }
            if self.amigos.lista.is_empty() {
                ui.label(self.t("Pásale tu ID a un amigo, o escribe aquí el suyo.", "Send your ID to a friend, or type theirs above."));
            }
            nota(ui, self.t(
                "Lo que mandes le llega si abre la app en las próximas 12 horas. Los archivos de tu PC no se envían.",
                "What you send arrives if they open the app within 12 hours. Files from your PC aren't sent.",
            ));
        });
        if let Some(f) = hacer {
            f(self);
        }
    }
}
