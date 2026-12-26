use crate::{locales, red};
use anyhow::{Context, Result};
use egui::{ColorImage, TextureFilter, TextureHandle, TextureOptions};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
};

enum Estado {
    Pedida,
    Lista(TextureHandle),
    Fallida,
}

type Pedido = (String, Option<Arc<Vec<u8>>>);

const MINI: &str = "mini:";

pub struct Imagenes {
    ctx: egui::Context,
    guardadas: HashMap<String, (Estado, f64)>,
    pedidos: mpsc::Sender<Pedido>,
    llegadas: mpsc::Receiver<(String, Result<ColorImage>)>,
}

fn abrir(modelos: &Path, clave: &str, datos: Option<Arc<Vec<u8>>>) -> Result<ColorImage> {
    let (clave, lado) = clave.strip_prefix(MINI).map_or((clave, 512), |c| (c, 256));
    let b = if let Some(d) = datos {
        d.to_vec()
    } else if let Some(ruta) = clave.strip_prefix("archivo:") {
        locales::portada(Path::new(ruta))?
    } else if let Some((juego, id)) = clave.strip_prefix("juego:").and_then(|c| c.split_once('/')) {
        let id: u32 = id.parse()?;
        let de = |j: &str| std::fs::read(modelos.join(j).join(format!("jukebox/canciones/{id}.png")));
        de(if juego == "jp" { "jp" } else { "global" }).or_else(|_| de("jp")).or_else(|_| de("global"))?
    } else if lado == 256 {
        red::descargar(&clave.replace("=w544-h544", "=w226-h226"))?
    } else {
        red::descargar(clave)?
    };
    let i = image::load_from_memory(&b).context("imagen dañada")?;
    let l = i.width().min(i.height());
    let i = i.crop_imm((i.width() - l) / 2, (i.height() - l) / 2, l, l);
    let i = if l > lado { i.resize(lado, lado, image::imageops::FilterType::Triangle) } else { i }.to_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i))
}

pub fn pared(ruta: &Path) -> Result<ColorImage> {
    let i = image::load_from_memory(&std::fs::read(ruta)?).context("no es una imagen que sepa abrir")?;
    let i = if i.width() > 2560 || i.height() > 2560 { i.resize(2560, 2560, image::imageops::FilterType::Triangle) } else { i }.to_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i))
}

impl Imagenes {
    pub fn nuevo(ctx: egui::Context, modelos: PathBuf) -> Self {
        let (pedidos, r) = mpsc::channel::<Pedido>();
        let (t, llegadas) = mpsc::channel();
        let r = Arc::new(Mutex::new(r));
        for _ in 0..4 {
            let (r, t, ctx, modelos) = (r.clone(), t.clone(), ctx.clone(), modelos.clone());
            std::thread::spawn(move || {
                loop {
                    let Ok((clave, datos)) = r.lock().unwrap().recv() else { return };
                    let imagen = abrir(&modelos, &clave, datos);
                    if t.send((clave, imagen)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        Self { ctx, guardadas: HashMap::new(), pedidos, llegadas }
    }

    pub fn recibir(&mut self) {
        let ahora = self.ctx.input(|i| i.time);
        for _ in 0..2 {
            let Ok((clave, r)) = self.llegadas.try_recv() else { break };
            let suave = TextureOptions { mipmap_mode: Some(TextureFilter::Linear), ..TextureOptions::LINEAR };
            let e = match r {
                Ok(i) => Estado::Lista(self.ctx.load_texture(&clave, i, suave)),
                Err(_) => Estado::Fallida,
            };
            self.guardadas.insert(clave, (e, ahora));
            self.ctx.request_repaint();
        }
        if self.guardadas.len() > 300 {
            self.guardadas.retain(|_, (e, visto)| matches!(e, Estado::Pedida) || ahora - *visto < 30.0);
        }
    }

    pub fn aportar(&mut self, clave: &str, datos: &Arc<Vec<u8>>) {
        if !self.guardadas.contains_key(clave) {
            self.guardadas.insert(clave.into(), (Estado::Pedida, 0.0));
            let _ = self.pedidos.send((clave.into(), Some(datos.clone())));
        }
    }

    fn lista(&mut self, clave: &str, ahora: f64) -> Option<TextureHandle> {
        let (e, visto) = self.guardadas.get_mut(clave)?;
        *visto = ahora;
        if let Estado::Lista(t) = e { Some(t.clone()) } else { None }
    }

    pub fn ver(&mut self, clave: Option<&str>, grande: bool) -> Option<TextureHandle> {
        let clave = clave?;
        let ahora = self.ctx.input(|i| i.time);
        if clave.starts_with("memoria:") {
            return self.lista(clave, ahora);
        }
        let mini = format!("{MINI}{clave}");
        if !grande && let Some(t) = self.lista(clave, ahora) {
            return Some(t);
        }
        let esta = if grande { clave } else { &mini };
        if !self.guardadas.contains_key(esta) {
            self.guardadas.insert(esta.into(), (Estado::Pedida, ahora));
            let _ = self.pedidos.send((esta.into(), None));
        }
        self.lista(esta, ahora).or_else(|| if grande { self.lista(&mini, ahora) } else { None })
    }
}
