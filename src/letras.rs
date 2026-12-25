//! Las letras de las canciones, con sus tiempos. Las del juego salen del propio juego; las demás, de YouTube
//! Music o de LRCLIB (https://lrclib.net), una base de datos libre. Se guardan en `datos/letras`.

use crate::{
    cancion::Cancion,
    red::{WEB, buscar, codificar},
    romaji::{Diccionario, es_japones, sin_lecturas, sin_radicales},
    youtube,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashMap, path::Path};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Verso {
    pub segundo: f32,
    /// Vacío en las pausas. Puede llevar lecturas: `[palabra]<lectura>`.
    pub texto: String,
    /// La traducción oficial al inglés, si la hay.
    pub oficial: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Letra {
    pub versos: Vec<Verso>,
    pub con_tiempos: bool,
    /// Es de la versión completa y suena la del juego, que está recortada.
    pub de_la_completa: bool,
    /// Por idioma («es», «en», «ja»), una por verso.
    pub traducciones: HashMap<String, Vec<String>>,
    /// Lo que ha cuadrado la persona a mano: desde este segundo de la canción, sumar tanto a los versos.
    pub anclas: Vec<(f32, f32)>,
    /// Uno por verso. Se saca en un momento, así que no se guarda.
    #[serde(skip)]
    pub romaji: Vec<String>,
}

impl Letra {
    pub fn es_japonesa(&self) -> bool {
        self.versos.iter().any(|v| es_japones(&v.texto))
    }

    /// Lo que se ve de cada verso.
    pub fn texto(&self, i: usize) -> String {
        sin_lecturas(&self.versos[i].texto)
    }

    pub fn poner_romaji(&mut self) {
        let d = Diccionario::abrir();
        self.romaji = self.versos.iter().map(|v| if es_japones(&v.texto) { d.romaji(&v.texto) } else { String::new() }).collect();
    }

    /// En qué punto de la letra va la canción.
    fn en_la_letra(&self, segundo: f32) -> f32 {
        let mas = self.anclas.iter().rev().find(|a| a.0 <= segundo).map_or(0.0, |a| a.1);
        segundo - mas
    }

    /// El verso que se canta. `None` antes del primero.
    pub fn verso(&self, segundo: f32) -> Option<usize> {
        // Un pelo antes: da tiempo a leerlo.
        let t = self.en_la_letra(segundo) + 0.15;
        self.versos.partition_point(|v| v.segundo <= t).checked_sub(1)
    }

    /// Cuánto falta para que empiece `i`.
    pub fn falta(&self, i: usize, segundo: f32) -> f32 {
        self.versos[i].segundo - self.en_la_letra(segundo)
    }

    /// La persona dice que en este segundo se canta el verso `i`.
    pub fn cuadrar(&mut self, i: usize, segundo: f32) {
        // Al principio, lo que falla es la canción entera; más adelante, solo desde un corte.
        let desde = if self.anclas.is_empty() && segundo < 45.0 { 0.0 } else { segundo };
        self.anclas.retain(|a| a.0 < desde && desde - a.0 > 3.0);
        self.anclas.push((desde, segundo - self.versos[i].segundo));
    }
}

/// De un .json de los que hace el extractor.
pub fn del_juego(ruta: &Path) -> Result<Letra> {
    Ok(Letra { versos: serde_json::from_slice(&std::fs::read(ruta)?)?, con_tiempos: true, ..Default::default() })
}

/// La letra de una canción de fuera del juego, limpia.
pub fn buscar_letra(c: &Cancion, video: Option<&str>) -> Result<Option<Letra>> {
    Ok(buscar_en_todas(c, video)?.map(|mut l| {
        l.versos.iter_mut().for_each(|v| v.texto = sin_radicales(&v.texto));
        l
    }))
}

/// La letra de una canción de fuera del juego, o `None` si no la tiene nadie. `video`: el suyo de YouTube, si se sabe.
fn buscar_en_todas(c: &Cancion, video: Option<&str>) -> Result<Option<Letra>> {
    if let crate::cancion::Fuente::Archivo(p) = &c.fuente
        && let Some(l) = std::fs::read(p.with_extension("lrc")).ok().and_then(|b| de_lrc(&String::from_utf8_lossy(&b)))
    {
        return Ok(Some(l));
    }
    let mut fallo = None;
    let mut sin_tiempos = None;
    let mut probar = |r: Result<Option<Letra>>| match r {
        Ok(Some(l)) if l.con_tiempos => Some(l),
        Ok(l) => {
            sin_tiempos = sin_tiempos.take().or(l);
            None
        }
        Err(e) => {
            fallo = Some(e);
            None
        }
    };
    let video = match video {
        Some(v) => Some(v.to_owned()),
        None => youtube::la_misma(c),
    };
    if let Some(l) = video.and_then(|v| probar(youtube::letra(&v))) {
        return Ok(Some(l));
    }
    if let Some(l) = probar(de_lrclib(c)) {
        return Ok(Some(l));
    }
    match (sin_tiempos, fallo) {
        (None, Some(e)) => Err(e),
        (l, _) => Ok(l),
    }
}

/// El título sin lo que le ponen los vídeos: «(Official Video)», «【MV】»…
fn titulo_limpio(s: &str) -> String {
    let (mut r, mut dentro) = (String::new(), 0);
    for c in s.chars() {
        match c {
            '(' | '[' | '【' | '（' => dentro += 1,
            ')' | ']' | '】' | '）' => dentro = (dentro - 1).max(0),
            _ if dentro == 0 => r.push(c),
            _ => {}
        }
    }
    let r = r.split_whitespace().collect::<Vec<_>>().join(" ");
    if r.is_empty() { s.trim().into() } else { r }
}

fn de_lrclib(c: &Cancion) -> Result<Option<Letra>> {
    let (mut titulo, mut artista) = (titulo_limpio(&c.titulo), c.artista.split([',', '&', '、']).next().unwrap_or("").trim().to_owned());
    if titulo.is_empty() {
        return Ok(None);
    }
    // Muchos vídeos se llaman «Artista - Título».
    if let Some((a, t)) = titulo.clone().split_once(" - ") {
        (artista, titulo) = (a.trim().into(), t.trim().into());
    }
    let url = format!("https://lrclib.net/api/search?track_name={}&artist_name={}", codificar(&titulo), codificar(&artista));
    let mut r = WEB.get(&url).call()?;
    ensure!(r.status().is_success(), "LRCLIB respondió {}", r.status().as_u16());
    let l: Vec<Value> = r.body_mut().read_json()?;
    let lejos = |v: &Value| (v["duration"].as_f64().unwrap_or(0.0) as f32 - c.duracion).abs();
    let cerca = l.iter().filter(|v| v["syncedLyrics"].is_string() && c.duracion > 0.0 && lejos(v) < 3.0).min_by(|a, b| lejos(a).total_cmp(&lejos(b)));
    if let Some(l) = cerca.and_then(|v| de_lrc(v["syncedLyrics"].as_str()?)) {
        return Ok(Some(l));
    }
    Ok(l.iter().find_map(|v| v["plainLyrics"].as_str()).map(sin_tiempos))
}

pub fn sin_tiempos(texto: &str) -> Letra {
    Letra { versos: texto.trim().lines().map(|l| Verso { texto: l.trim().into(), ..Default::default() }).collect(), ..Default::default() }
}

/// `[mm:ss.xx] verso`, y puede haber varios tiempos en la misma línea.
fn de_lrc(texto: &str) -> Option<Letra> {
    let mut versos = vec![];
    let mut antes = 0.0;
    for l in texto.trim_start_matches('\u{feff}').lines() {
        let (mut resto, mut tiempos) = (l.trim(), vec![]);
        while let Some((t, tras)) = resto.strip_prefix('[').and_then(|r| r.split_once(']')) {
            let Some((m, s)) = t.split_once(':') else { break };
            if m == "offset" {
                antes = s.trim().parse::<f32>().unwrap_or(0.0) / 1000.0;
            }
            if let (Ok(m), Ok(s)) = (m.trim().parse::<f32>(), s.trim().replace(',', ".").parse::<f32>()) {
                tiempos.push(m * 60.0 + s);
            }
            resto = tras.trim_start();
        }
        versos.extend(tiempos.iter().map(|t| Verso { segundo: *t, texto: resto.into(), ..Default::default() }));
    }
    versos.iter_mut().for_each(|v| v.segundo -= antes);
    versos.sort_by(|a, b| a.segundo.total_cmp(&b.segundo));
    (versos.iter().any(|v| !v.texto.is_empty())).then(|| Letra { versos, con_tiempos: true, ..Default::default() })
}

/// La letra en `a` («es», «en» o «ja»), verso a verso. Vacía si ya estaba en ese idioma.
pub fn traducir(l: &Letra, a: &str) -> Result<Vec<String>> {
    if a == "en" && l.versos.iter().any(|v| !v.oficial.is_empty()) && l.versos.iter().all(|v| v.texto.is_empty() || !v.oficial.is_empty()) {
        return Ok(l.versos.iter().map(|v| v.oficial.clone()).collect());
    }
    // De la oficial en inglés sale mejor que del japonés. Los estribillos se piden una vez.
    let de: Vec<String> = l.versos.iter().map(|v| if v.oficial.is_empty() || a == "ja" { sin_lecturas(&v.texto) } else { v.oficial.clone() }).collect();
    let mut distintos: Vec<&str> = vec![];
    for s in de.iter().map(|s| s.trim()).filter(|s| s.chars().any(char::is_alphabetic)) {
        if !distintos.contains(&s) {
            distintos.push(s);
        }
    }
    let mut hechos = HashMap::new();
    let mut i = 0;
    while i < distintos.len() {
        let (mut n, mut letras) = (0, 0);
        while i + n < distintos.len() && (n == 0 || letras + distintos[i + n].len() < 3500 && n < 100) {
            letras += distintos[i + n].len() + 1;
            n += 1;
        }
        let tanda = &distintos[i..i + n];
        let r = pedir_traduccion(tanda, a)?;
        hechos.extend(tanda.iter().copied().zip(r));
        i += n;
    }
    let r: Vec<String> = de.iter().map(|s| hechos.get(s.trim()).cloned().unwrap_or_default()).collect();
    let llano = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let iguales = l.versos.iter().zip(&r).filter(|(v, t)| !t.is_empty() && llano(&sin_lecturas(&v.texto)) == llano(t)).count();
    let llenos = r.iter().filter(|t| !t.is_empty()).count();
    Ok(if iguales * 10 >= llenos * 8 { vec![] } else { r })
}

/// Una respuesta por texto. Son las direcciones que usan las extensiones de Google; si una no quiere, la otra.
fn pedir_traduccion(textos: &[&str], a: &str) -> Result<Vec<String>> {
    let mut estado = 0;
    for (sitio, cliente) in [("translate.googleapis.com", "gtx"), ("clients5.google.com", "dict-chrome-ex")] {
        let campos: Vec<(&str, &str)> = textos.iter().map(|t| ("q", *t)).collect();
        let Ok(mut r) = WEB.post(format!("https://{sitio}/translate_a/t?client={cliente}&sl=auto&tl={a}")).send_form(campos) else { continue };
        estado = r.status().as_u16();
        if !r.status().is_success() {
            continue;
        }
        let v: Value = r.body_mut().read_json()?;
        // [["traducción", "idioma"], …]
        let l: Vec<String> = v.as_array().into_iter().flatten().filter_map(|x| x.as_str().or(x[0].as_str())).map(|s| s.trim().to_owned()).collect();
        if l.len() == textos.len() {
            return Ok(l);
        }
    }
    anyhow::bail!("No he podido traducir la letra ({estado})")
}

/// Lo que manda YouTube Music a su app de Android: es la única que da los tiempos.
pub fn de_youtube(v: &Value) -> Option<Letra> {
    let mut l = vec![];
    buscar(v, "timedLyricsData", &mut l);
    if let Some(l) = l.first().and_then(|l| l.as_array()) {
        let mut versos: Vec<Verso> = vec![];
        for x in l {
            let ms = |k: &str| x["cueRange"][k].as_str().and_then(|s| s.parse::<f32>().ok()).map(|n| n / 1000.0);
            let (Some(texto), Some(a), Some(b)) = (x["lyricLine"].as_str(), ms("startTimeMilliseconds"), ms("endTimeMilliseconds")) else { continue };
            let texto = if texto.trim().chars().all(|c| "♪♫♬ ".contains(c)) { "" } else { texto.trim() };
            versos.push(Verso { segundo: a, texto: texto.into(), ..Default::default() });
            versos.push(Verso { segundo: b, ..Default::default() }); // si hay hueco hasta el siguiente, es una pausa
        }
        let mut r: Vec<Verso> = vec![];
        for (i, x) in versos.iter().enumerate() {
            let hueco = versos.get(i + 1).map_or(f32::MAX, |s| s.segundo - x.segundo);
            if !x.texto.is_empty() || hueco > 3.0 && r.last().is_some_and(|y| !y.texto.is_empty()) {
                r.push(x.clone());
            }
        }
        if r.iter().any(|v| !v.texto.is_empty()) {
            return Some(Letra { versos: r, con_tiempos: true, ..Default::default() });
        }
    }
    let mut l = vec![];
    buscar(v, "musicDescriptionShelfRenderer", &mut l);
    let t: String = l.first()?["description"]["runs"].as_array()?.iter().filter_map(|x| x["text"].as_str()).collect();
    (!t.trim().is_empty()).then(|| sin_tiempos(&t))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn letra(t: &[(f32, &str)]) -> Letra {
        Letra { versos: t.iter().map(|(s, t)| Verso { segundo: *s, texto: (*t).into(), ..Default::default() }).collect(), con_tiempos: true, ..Default::default() }
    }

    #[test]
    fn se_lee_un_lrc() {
        let l = de_lrc("[ar:Alguien]\n[00:12.50]uno\n[00:20.00][01:05.25] dos\n[00:30]").unwrap();
        let v: Vec<_> = l.versos.iter().map(|v| (v.segundo, v.texto.as_str())).collect();
        assert_eq!(v, [(12.5, "uno"), (20.0, "dos"), (30.0, ""), (65.25, "dos")]);
        assert!(de_lrc("solo texto").is_none());
    }

    #[test]
    fn va_con_la_cancion_y_se_cuadra() {
        let mut l = letra(&[(10.0, "a"), (20.0, "b"), (80.0, "c"), (90.0, "d")]);
        assert_eq!((l.verso(5.0), l.verso(10.0), l.verso(19.0), l.verso(85.0)), (None, Some(0), Some(0), Some(2)));
        l.cuadrar(0, 12.0); // todo va dos segundos tarde
        assert_eq!((l.verso(11.0), l.verso(12.0), l.verso(22.0)), (None, Some(0), Some(1)));
        l.cuadrar(2, 50.0); // y hay un corte: a los 50 ya se canta la tercera
        assert_eq!((l.verso(22.0), l.verso(49.0), l.verso(50.0), l.verso(60.0)), (Some(1), Some(1), Some(2), Some(3)));
        l.cuadrar(2, 51.0); // corregirlo no deja dos cortes seguidos
        assert_eq!(l.anclas.len(), 2);
    }

    #[test]
    fn titulos() {
        assert_eq!(titulo_limpio("【MV】Cosa (Official Video)"), "Cosa");
        assert_eq!(titulo_limpio("(Cosa)"), "(Cosa)");
    }
}

#[cfg(test)]
mod pruebas_en_linea {
    use super::*;
    use crate::cancion::Fuente;

    /// Sin enseñar la letra: solo cuántos versos salen y si cuadran.
    #[test]
    #[ignore = "necesita internet"]
    fn se_encuentran() {
        let c = |t: &str, a: &str, d: f32| Cancion { titulo: t.into(), artista: a.into(), duracion: d, album: String::new(), portada: None, de: None, fuente: Fuente::Spotify("x".into()) };
        for (c, video) in [(c("アイドル", "YOASOBI", 213.0), None), (c("Bohemian Rhapsody", "Queen", 354.0), None), (c("Me gustas tú", "Manu Chao", 240.0), None), (c("zxqv no existe", "nadie", 10.0), None)] {
            let l = buscar_letra(&c, video);
            let Ok(Some(mut l)) = l else {
                println!("{}: {}", c.titulo, if l.is_ok() { "no hay".into() } else { format!("{:?}", l.err()) });
                continue;
            };
            l.poner_romaji();
            let t = traducir(&l, "es").unwrap();
            println!("{}: {} versos, tiempos {}, primero {:?}, japonesa {}, romaji {}, traducidos {}", c.titulo, l.versos.len(), l.con_tiempos, l.versos.first().map(|v| v.segundo), l.es_japonesa(), l.romaji.iter().filter(|r| !r.is_empty()).count(), t.iter().filter(|t| !t.is_empty()).count());
            assert!(l.versos.len() > 10 && (t.is_empty() || t.len() == l.versos.len()));
            assert!(l.romaji.iter().all(|r| !es_japones(r)), "{:?}", l.romaji.iter().find(|r| es_japones(r)));
        }
        let lrc = de_lrclib(&c("Bohemian Rhapsody", "Queen", 354.0)).unwrap().unwrap();
        println!("LRCLIB: {} versos, tiempos {}", lrc.versos.len(), lrc.con_tiempos);
    }
}
