//! Búsqueda en YouTube Music (sin cuenta) y el reproductor, que es la propia web
//! de YouTube Music en una ventana aparte: ver reproductor.rs.

use crate::{
    cancion::{Cancion, Fuente},
    red::{WEB, buscar, parametro, primero},
    reproductor::{Aviso, Orden},
};
use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
};

fn pedir(punto: &str, cuerpo: Value) -> Result<Value> {
    pedir_como("WEB_REMIX", "1.20261201.01.00", punto, cuerpo)
}

fn pedir_como(cliente: &str, version: &str, punto: &str, mut cuerpo: Value) -> Result<Value> {
    cuerpo["context"] = json!({"client": {"clientName": cliente, "clientVersion": version, "hl": "es", "gl": "ES"}});
    let mut r = WEB
        .post(format!("https://music.youtube.com/youtubei/v1/{punto}?prettyPrint=false"))
        .header("Origin", "https://music.youtube.com")
        .send_json(&cuerpo)?;
    if !r.status().is_success() {
        return Err(match r.status().as_u16() {
            403 | 429 => anyhow!("YouTube Music ha frenado las búsquedas por ahora: prueba dentro de un rato"),
            n => anyhow!("YouTube Music respondió {n}"),
        });
    }
    Ok(r.body_mut().with_config().limit(30 << 20).read_json()?)
}

fn segundos(s: &str) -> Option<f32> {
    let partes: Vec<u32> = s.split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    (partes.len() >= 2).then(|| partes.iter().fold(0, |a, p| a * 60 + p) as f32)
}

fn cancion(v: &Value) -> Option<Cancion> {
    let id = v["playlistItemData"]["videoId"].as_str()?;
    let columnas = v["flexColumns"].as_array()?;
    let textos = |i: usize| -> Vec<&str> {
        columnas
            .get(i)
            .and_then(|c| c["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"].as_array())
            .map(|r| r.iter().filter_map(|x| x["text"].as_str()).collect())
            .unwrap_or_default()
    };
    // "Artista • Álbum • 3:33"; en las listas, la duración y el álbum van en otra columna.
    let detalle = textos(1).concat();
    let grupos: Vec<&str> = detalle.split(" • ").collect();
    let fija = primero(&v["fixedColumns"], "text").and_then(|t| t["runs"][0]["text"].as_str());
    let duracion = grupos.iter().rev().find_map(|g| segundos(g)).or(fija.and_then(segundos)).unwrap_or(0.0);
    let album = grupos.get(1).filter(|g| segundos(g).is_none()).map(|g| g.to_string());
    let foto = primero(&v["thumbnail"], "thumbnails").and_then(|t| t.as_array()?.last()?["url"].as_str().map(portada_grande));
    Some(Cancion {
        fuente: Fuente::YouTube(id.into()),
        titulo: textos(0).concat(),
        artista: grupos.first().unwrap_or(&"").to_string(),
        album: album.unwrap_or_else(|| textos(2).concat()),
        duracion,
        portada: foto,
        de: None,
    })
}

/// Las miniaturas de YouTube Music llevan el tamaño al final: `=w120-h120-l90-rj`.
fn portada_grande(url: &str) -> String {
    match url.rsplit_once("=w") {
        Some((base, _)) => format!("{base}=w544-h544-l90-rj"),
        None => url.to_owned(),
    }
}

pub fn buscar_canciones(texto: &str) -> Result<Vec<Cancion>> {
    let texto = texto.trim();
    let de_youtube = texto.contains("youtube.com/") || texto.contains("youtu.be/");
    let (v, uno) = if de_youtube {
        let id = parametro(texto, "v")
            .or_else(|| texto.split("youtu.be/").nth(1).map(|r| r.chars().take_while(|c| !"?&/".contains(*c)).collect()))
            .context("no reconozco ese enlace de YouTube")?;
        (pedir("player", json!({"videoId": id}))?, Some(id))
    } else {
        // Este parámetro es el filtro "Canciones" de la web.
        (pedir("search", json!({"query": texto, "params": "EgWKAQIIAWoKEAkQBRAKEAMQBA=="}))?, None)
    };
    if let Some(id) = uno {
        let d = &v["videoDetails"];
        return Ok(vec![Cancion {
            titulo: d["title"].as_str().context("ese vídeo no está disponible")?.into(),
            artista: d["author"].as_str().unwrap_or_default().trim_end_matches(" - Topic").into(),
            album: String::new(),
            duracion: d["lengthSeconds"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0.0),
            portada: primero(d, "thumbnails").and_then(|t| t.as_array()?.last()?["url"].as_str().map(portada_grande)),
            fuente: Fuente::YouTube(id),
            de: None,
        }]);
    }
    let mut filas = vec![];
    buscar(&v, "musicResponsiveListItemRenderer", &mut filas);
    Ok(filas.into_iter().filter_map(cancion).collect())
}

/// Una playlist entera, con su nombre. La web las da de cien en cien.
pub fn playlist(id: &str) -> Result<(String, Vec<Cancion>)> {
    let mut v = pedir("browse", json!({"browseId": format!("VL{id}")}))?;
    let nombre = primero(&v, "musicResponsiveHeaderRenderer")
        .and_then(|c| c["title"]["runs"][0]["text"].as_str())
        .or_else(|| primero(&v, "microformatDataRenderer")?["title"].as_str())
        .unwrap_or("YouTube Music")
        .to_owned();
    let mut r: Vec<Cancion> = vec![];
    for _ in 0..50 {
        // Al final puede haber sugerencias, que no son de la lista.
        let trozo = primero(&v, "musicPlaylistShelfRenderer").or_else(|| primero(&v, "continuationItems")).or_else(|| primero(&v, "musicShelfRenderer"));
        let Some(trozo) = trozo else { break };
        let mut filas = vec![];
        buscar(trozo, "musicResponsiveListItemRenderer", &mut filas);
        r.extend(filas.into_iter().filter_map(cancion));
        let sigue = primero(trozo, "continuationItemRenderer").and_then(|c| primero(c, "token")).and_then(|t| t.as_str());
        let Some(sigue) = sigue.map(str::to_owned) else { break };
        v = pedir("browse", json!({"continuation": sigue}))?;
    }
    Ok((nombre, r))
}

fn llano(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// De lo encontrado, la grabación que de verdad es la canción del juego.
fn mejor_del_juego(l: Vec<Cancion>, titulos: &[&str]) -> Option<Cancion> {
    let suyos: Vec<String> = titulos.iter().map(|t| llano(t)).filter(|t| !t.is_empty()).collect();
    let nota = |c: &Cancion| {
        let (t, crudo) = (llano(&c.titulo), c.titulo.to_lowercase());
        let de_uma = ["ウマ娘", "umamusume", "uma musume", "winning live", "animation derby", "starting gate", "cv:", "cv.", "cv "]
            .iter()
            .any(|x| format!("{} {}", c.album, c.artista).to_lowercase().contains(x));
        let igual = suyos.iter().any(|s| *s == t);
        let parecida = suyos.iter().any(|s| t.contains(s.as_str()));
        let otra_version = ["ver", "remix", "off vocal", "instrumental", "カラオケ", "karaoke", "cover", "size", "mix", "piano", "オルゴール"]
            .iter()
            .any(|x| crudo.contains(x) && !titulos.iter().any(|t| t.to_lowercase().contains(x)));
        // Un título igual no basta: "Beyond" o "VOLTAGE" también son de otra gente.
        if !(de_uma && parecida) {
            return 0;
        }
        10 + if igual { 10 } else { 0 } - if otra_version { 6 } else { 0 }
    };
    let mut mejor: Option<(i32, Cancion)> = None;
    for c in l {
        let n = nota(&c);
        if n > mejor.as_ref().map_or(0, |m| m.0) {
            mejor = Some((n, c));
        }
    }
    mejor.map(|m| m.1)
}

/// Busca una canción del juego por su título original y, si no aparece, por el inglés: para sus «me gusta» y su letra.
pub fn buscar_del_juego(original: &str, ingles: &str) -> Result<Cancion> {
    for (i, q) in [format!("{original} ウマ娘 プリティーダービー"), format!("{ingles} Umamusume"), original.to_owned()].iter().enumerate() {
        if i == 1 && original == ingles {
            continue;
        }
        if let Some(c) = mejor_del_juego(buscar_canciones(q)?, &[original, ingles]) {
            return Ok(c);
        }
    }
    anyhow::bail!("«{ingles}» no está en YouTube Music")
}

/// La letra de un vídeo, si YouTube Music la tiene.
pub fn letra(video: &str) -> Result<Option<crate::letras::Letra>> {
    let v = pedir("next", json!({"videoId": video}))?;
    let mut l = vec![];
    buscar(&v, "browseId", &mut l);
    let Some(id) = l.iter().filter_map(|x| x.as_str()).find(|x| x.starts_with("MPLY")) else { return Ok(None) };
    let movil = pedir_como("ANDROID_MUSIC", "7.21.50", "browse", json!({"browseId": id})).ok().and_then(|v| crate::letras::de_youtube(&v));
    if movil.is_some() {
        return Ok(movil);
    }
    Ok(crate::letras::de_youtube(&pedir("browse", json!({"browseId": id}))?))
}

/// El vídeo de una canción de Spotify, del ordenador o de otro programa: mismo título y misma duración.
pub fn la_misma(c: &Cancion) -> Option<String> {
    let t = llano(&c.titulo);
    let l = buscar_canciones(&format!("{} {}", c.titulo, c.artista)).ok()?;
    let sirve = |x: &&Cancion| c.duracion > 0.0 && (x.duracion - c.duracion).abs() < 3.0 && { let s = llano(&x.titulo); !s.is_empty() && (s.contains(&t) || t.contains(&s)) };
    l.iter().find(sirve).and_then(|x| if let Fuente::YouTube(v) = &x.fuente { Some(v.clone()) } else { None })
}

/// Los «me gusta» de un vídeo, tal como salen en su página.
pub fn likes(video: &str) -> Result<u64> {
    let mut r = WEB
        .post("https://www.youtube.com/youtubei/v1/next?prettyPrint=false")
        .send_json(json!({"videoId": video, "context": {"client": {"clientName": "WEB", "clientVersion": "2.20261201.01.00", "hl": "en", "gl": "US"}}}))?;
    if !r.status().is_success() {
        return Err(anyhow!("YouTube Music respondió {}", r.status().as_u16()));
    }
    contar_likes(&r.body_mut().with_config().limit(30 << 20).read_to_string()?).context("ese vídeo no enseña sus «me gusta»")
}

fn contar_likes(pagina: &str) -> Option<u64> {
    let resto = pagina.split("like this video along with ").nth(1)?;
    resto.split(' ').next()?.replace(',', "").parse().ok()
}

/// La ventana de YouTube Music, que se abre la primera vez que hace falta.
pub struct VentanaYt {
    proceso: Child,
    entrada: ChildStdin,
}

impl VentanaYt {
    pub fn abrir(datos: &std::path::Path, extensiones: &std::path::Path, avisos: mpsc::Sender<Aviso>, ctx: egui::Context) -> Result<Self> {
        const SIN_CONSOLA: u32 = 0x0800_0000;
        let mut proceso = Command::new(std::env::current_exe()?)
            .arg("--reproductor")
            .arg(datos)
            .arg(extensiones)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .creation_flags(SIN_CONSOLA)
            .spawn()?;
        crate::medios::VENTANA_PROPIA.store(true, std::sync::atomic::Ordering::Relaxed);
        let entrada = proceso.stdin.take().context("sin entrada")?;
        let salida = proceso.stdout.take().context("sin salida")?;
        std::thread::spawn(move || {
            for linea in BufReader::new(salida).lines().map_while(Result::ok) {
                if let Ok(a) = serde_json::from_str::<Aviso>(&linea)
                    && avisos.send(a).is_err()
                {
                    return;
                }
                ctx.request_repaint();
            }
            let _ = avisos.send(Aviso::Cerrado);
            ctx.request_repaint();
        });
        Ok(Self { proceso, entrada })
    }

    pub fn mandar(&mut self, o: &Orden) -> Result<()> {
        writeln!(self.entrada, "{}", serde_json::to_string(o)?)?;
        self.entrada.flush()?;
        Ok(())
    }
}

impl Drop for VentanaYt {
    fn drop(&mut self) {
        crate::medios::VENTANA_PROPIA.store(false, std::sync::atomic::Ordering::Relaxed);
        let _ = self.mandar(&Orden::Salir);
        for _ in 0..20 {
            if !matches!(self.proceso.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = self.proceso.kill();
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn duraciones() {
        assert_eq!(segundos("3:33"), Some(213.0));
        assert_eq!(segundos("1:02:03"), Some(3723.0));
        assert_eq!(segundos("WINNING LIVE 06"), None);
        assert_eq!(segundos("45"), None);
    }

    #[test]
    fn no_confunde_canciones() {
        let c = |titulo: &str, artista: &str, album: &str| Cancion {
            fuente: Fuente::YouTube(format!("{titulo}{artista}")),
            titulo: titulo.into(),
            artista: artista.into(),
            album: album.into(),
            duracion: 1.0,
            portada: None,
            de: None,
        };
        let l = vec![
            c("Beyond", "Leon Bridges", "Good Thing"),
            c("Beyond (off vocal)", "x", "ウマ娘 WINNING LIVE 30"),
            c("Beyond", "Special Week (CV: Azumi Waki)", ""),
        ];
        assert_eq!(mejor_del_juego(l.clone(), &["Beyond"]).unwrap().artista, "Special Week (CV: Azumi Waki)");
        assert!(mejor_del_juego(l[..1].to_vec(), &["Beyond"]).is_none());
    }

    #[test]
    fn cuenta_likes() {
        assert_eq!(contar_likes(r#""label":"like this video along with 87,254 other people""#), Some(87254));
        assert_eq!(contar_likes(r#""label":"like this video along with 1 other person""#), Some(1));
        assert_eq!(contar_likes(r#""label":"I like this""#), None);
    }

    #[test]
    fn portadas() {
        assert_eq!(portada_grande("https://x/abc=w60-h60-l90-rj"), "https://x/abc=w544-h544-l90-rj");
        assert_eq!(portada_grande("https://i.ytimg.com/vi/a/hq.jpg"), "https://i.ytimg.com/vi/a/hq.jpg");
    }

    #[test]
    #[ignore = "usa internet"]
    fn playlist_de_verdad() {
        let id = std::env::var("PLAYLIST").unwrap();
        let (n, l) = playlist(&id).unwrap();
        let distintas: std::collections::HashSet<_> = l.iter().map(|c| &c.fuente).collect();
        println!("{n}: {} canciones, {} distintas; {:?}", l.len(), distintas.len(), l.last());
        assert!(!l.is_empty() && l.iter().all(|c| !c.titulo.is_empty()));
    }

    #[test]
    #[ignore = "usa internet"]
    fn busca_de_verdad() {
        let r = buscar_canciones("bakushin bakushin bakushinshin").unwrap();
        println!("{:#?}", &r[..3]);
        assert!(r.len() > 5 && r.iter().all(|c| !c.titulo.is_empty() && !c.artista.is_empty()));
        assert!(r[0].duracion > 0.0 && r[0].portada.is_some() && !r[0].album.is_empty());
        let Fuente::YouTube(id) = &r[0].fuente else { panic!() };
        let uno = buscar_canciones(&format!("https://music.youtube.com/watch?v={id}")).unwrap();
        assert_eq!(uno.len(), 1);
        println!("{uno:#?}");
    }
}
