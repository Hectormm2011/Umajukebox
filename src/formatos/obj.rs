use super::{Alfa, Caras, Escena, lineal};
use anyhow::Result;
use glam::Vec3;
use std::collections::HashMap;

fn numeros(s: &str) -> Vec<f32> {
    s.split_whitespace().map_while(|x| x.parse().ok()).collect()
}

fn vector(s: &str) -> Vec3 {
    let n = numeros(s);
    Vec3::from_array(std::array::from_fn(|i| n.get(i).copied().unwrap_or(0.0)))
}

fn archivo(s: &str) -> &str {
    let mut s = s.trim();
    while s.starts_with('-') {
        s = s.split_once(char::is_whitespace).map_or("", |x| x.1.trim_start());
        while let Some((a, b)) = s.split_once(char::is_whitespace) && (a.parse::<f32>().is_ok() || ["on", "off"].contains(&a)) {
            s = b.trim_start();
        }
    }
    s
}

pub fn leer(b: &[u8], e: &mut Escena) -> Result<()> {
    let t = String::from_utf8_lossy(b).replace("\\\r\n", " ").replace("\\\n", " ");
    let (mut v, mut vt, mut vn) = (vec![], vec![], vec![]);
    let mut c = Caras::default();
    let (mut con_uv, mut con_nor, mut suave) = (true, true, true);
    let mut nombres: Vec<String> = vec![];
    let (mut ahora, mut libros) = (0, vec![]);
    for l in t.lines() {
        let l = l.trim();
        let (que, resto) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
        match que {
            "v" => v.push(vector(resto)),
            "vt" => vt.push(vector(resto)),
            "vn" => vn.push(vector(resto)),
            "s" => suave = !["off", "0"].contains(&resto.trim()),
            "usemtl" => {
                let n = resto.trim();
                ahora = nombres.iter().position(|x| x == n).unwrap_or_else(|| {
                    nombres.push(n.into());
                    nombres.len() - 1
                });
            }
            "mtllib" => libros.push(resto.trim().to_owned()),
            "f" => {
                let mut l = vec![];
                for x in resto.split_whitespace() {
                    let mut p = x.split('/').map(|n| n.parse::<i64>().ok());
                    let en = |n: Option<Option<i64>>, hay: usize| n.flatten().map(|n| if n < 0 { hay as i64 + n } else { n - 1 }).filter(|n| (0..hay as i64).contains(n)).map(|n| n as usize);
                    let (a, b, d) = (en(p.next(), v.len()), en(p.next(), vt.len()), en(p.next(), vn.len()));
                    l.extend(a.map(|a| (a, b, d)));
                }
                if l.len() < 3 {
                    continue;
                }
                if nombres.is_empty() {
                    nombres.push(String::new());
                }
                for (a, b, d) in l {
                    c.esquinas.push(a as u32);
                    con_uv &= b.is_some();
                    con_nor &= d.is_some();
                    c.uv.push(b.map_or([0.0; 2], |b: usize| [vt[b].x, 1.0 - vt[b].y]));
                    c.nor.push(d.map_or(Vec3::ZERO, |d: usize| vn[d]));
                }
                c.cerrar();
                c.material.push(ahora);
                c.planas.push(!suave);
            }
            _ => {}
        }
    }
    c.pos = v;
    if !con_nor {
        c.nor.clear();
    }
    if !con_uv && vt.is_empty() {
        c.uv.clear();
    }
    let mut hechos: HashMap<String, usize> = HashMap::new();
    for libro in libros {
        let Some(p) = e.cerca.buscar(&libro).map(|p| p.to_owned()) else { continue };
        let t = String::from_utf8_lossy(&std::fs::read(p)?).into_owned();
        for trozo in t.split("newmtl ").skip(1) {
            let nombre = trozo.lines().next().unwrap_or("").trim().to_owned();
            let (mut color, mut alfa, mut foto, mut tapa) = (Vec3::splat(0.8), 1.0, None, false);
            for l in trozo.lines().skip(1) {
                let l = l.trim();
                let (que, resto) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
                match que.to_lowercase().as_str() {
                    "kd" => color = vector(resto),
                    "d" => alfa = numeros(resto).first().copied().unwrap_or(1.0),
                    "tr" => alfa = 1.0 - numeros(resto).first().copied().unwrap_or(0.0),
                    "map_kd" => foto = e.foto_de(archivo(resto)),
                    "map_d" => tapa = true,
                    _ => {}
                }
            }
            let foto = foto.or_else(|| e.foto_del_material(&nombre));
            let color = if foto.is_some() { Vec3::ONE } else { color.to_array().map(lineal).into() };
            let alfa = if alfa > 0.0 { alfa } else { 1.0 };
            let como = if tapa || alfa < 0.99 { Alfa::Si } else { Alfa::SiSeVe };
            let m = e.material(nombre.clone(), color.extend(alfa).to_array(), foto, como);
            hechos.insert(nombre, m);
        }
    }
    let mats: Vec<Option<usize>> = nombres.iter().map(|n| Some(hechos.get(n).copied().unwrap_or_else(|| {
        let foto = e.foto_del_material(n);
        e.material(n.clone(), if foto.is_some() { [1.0; 4] } else { [0.6, 0.6, 0.6, 1.0] }, foto, Alfa::SiSeVe)
    }))).collect();
    e.anadir(c, &mats, false);
    Ok(())
}
