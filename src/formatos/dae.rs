use super::{Alfa, Caras, Escena, NO, lineal};
use anyhow::{Context, Result};
use glam::{Mat4, Quat, Vec3};
use roxmltree::{Document, Node};
use std::collections::HashMap;

type N<'a> = Node<'a, 'a>;

fn hijo<'a>(n: N<'a>, t: &str) -> Option<N<'a>> {
    n.children().find(|x| x.tag_name().name() == t)
}

fn hijos<'a>(n: N<'a>, t: &'static str) -> impl Iterator<Item = N<'a>> {
    n.children().filter(move |x| x.tag_name().name() == t)
}

fn dentro<'a>(n: N<'a>, t: &'static str) -> impl Iterator<Item = N<'a>> {
    n.descendants().filter(move |x| x.tag_name().name() == t)
}

fn nums(n: N) -> Vec<f32> {
    n.text().unwrap_or("").split_whitespace().map(|x| x.parse().unwrap_or(0.0)).collect()
}

fn enteros(n: N) -> Vec<usize> {
    n.text().unwrap_or("").split_whitespace().map(|x| x.parse::<i64>().map_or(usize::MAX, |x| usize::try_from(x).unwrap_or(usize::MAX))).collect()
}

fn matriz(l: &[f32]) -> Mat4 {
    l.get(..16).map_or(Mat4::IDENTITY, |l| Mat4::from_cols_slice(l).transpose())
}

struct Libro<'a> {
    por_id: HashMap<&'a str, N<'a>>,
    sitios: HashMap<usize, Mat4>,
    huesos: HashMap<usize, usize>,
    hechos: HashMap<String, Option<usize>>,
    ejes: Mat4,
}

struct Fuente {
    v: Vec<f32>,
    paso: usize,
}

impl Fuente {
    fn de(&self, i: usize) -> &[f32] {
        i.checked_mul(self.paso).and_then(|a| self.v.get(a..a + self.paso)).unwrap_or(&[0.0; 4])
    }
    fn v3(&self, i: usize) -> Vec3 {
        let s = self.de(i);
        if s.len() < 3 { Vec3::ZERO } else { Vec3::from_slice(s) }
    }
}

impl<'a> Libro<'a> {
    fn ir(&self, url: Option<&str>) -> Option<N<'a>> {
        self.por_id.get(url?.trim_start_matches('#')).copied()
    }

    fn fuente(&self, url: Option<&str>) -> Option<Fuente> {
        let n = self.ir(url)?;
        let paso = dentro(n, "accessor").next().and_then(|a| a.attribute("stride")?.parse().ok()).unwrap_or(1).max(1);
        Some(Fuente { v: nums(hijo(n, "float_array")?), paso })
    }

    fn sitio(&mut self, n: N<'a>) -> Mat4 {
        let clave = n.id().get_usize();
        if let Some(s) = self.sitios.get(&clave) {
            return *s;
        }
        let padre = n.parent().filter(|p| p.tag_name().name() == "node").map_or(self.ejes, |p| self.sitio(p));
        let mut m = padre;
        for x in n.children().filter(|x| x.is_element()) {
            let v = nums(x);
            let v3 = || Vec3::new(v[0], v[1], v[2]);
            m *= match x.tag_name().name() {
                "matrix" => matriz(&v),
                "translate" if v.len() >= 3 => Mat4::from_translation(v3()),
                "scale" if v.len() >= 3 => Mat4::from_scale(v3()),
                "rotate" if v.len() >= 4 => v3().try_normalize().map_or(Mat4::IDENTITY, |e| Mat4::from_quat(Quat::from_axis_angle(e, v[3].to_radians()))),
                _ => continue,
            };
        }
        self.sitios.insert(clave, m);
        m
    }

    fn hueso(&mut self, n: N<'a>, e: &mut Escena) -> usize {
        let clave = n.id().get_usize();
        if let Some(&h) = self.huesos.get(&clave) {
            return h;
        }
        let padre = n.parent().filter(|p| p.tag_name().name() == "node").map(|p| self.hueso(p, e));
        let nombre = n.attribute("name").or(n.attribute("sid")).or(n.attribute("id")).unwrap_or("").to_owned();
        let sitio = self.sitio(n);
        let h = e.hueso(nombre, padre, sitio);
        self.huesos.insert(clave, h);
        h
    }

    fn material(&mut self, url: &str, e: &mut Escena) -> Option<usize> {
        if let Some(m) = self.hechos.get(url) {
            return *m;
        }
        let m = self.ir(Some(url));
        let nombre = m.and_then(|m| m.attribute("name").or(m.attribute("id"))).unwrap_or(url).to_owned();
        let efecto = m.and_then(|m| self.ir(hijo(m, "instance_effect")?.attribute("url")));
        let (mut foto, mut color, mut alfa) = (None, [0.6, 0.6, 0.6, 1.0], Alfa::SiSeVe);
        if let Some(f) = efecto {
            let param = |sid: &str| dentro(f, "newparam").find(|x| x.attribute("sid") == Some(sid));
            let imagen = |t: N<'a>| {
                let mut s = t.attribute("texture")?.to_owned();
                for _ in 0..3 {
                    let Some(p) = param(&s) else { break };
                    let x = dentro(p, "source").next().and_then(|x| x.text()).or(dentro(p, "init_from").next().and_then(|x| x.text()));
                    s = x.or(dentro(p, "instance_image").next().and_then(|x| x.attribute("url")))?.trim().trim_start_matches('#').to_owned();
                }
                let i = self.ir(Some(&s))?;
                let x = dentro(i, "init_from").next()?;
                Some(dentro(x, "ref").next().unwrap_or(x).text()?.trim().to_owned())
            };
            let de = ["diffuse", "emission"].iter().find_map(|x| dentro(f, x).next().filter(|x| dentro(*x, "texture").next().is_some())).or(dentro(f, "diffuse").next());
            if let Some(d) = de {
                foto = dentro(d, "texture").next().and_then(imagen).and_then(|r| e.foto_de(&r));
                if let Some(c) = hijo(d, "color").map(nums).filter(|c| c.len() >= 3) {
                    color = [lineal(c[0]), lineal(c[1]), lineal(c[2]), 1.0];
                }
            }
            if dentro(f, "transparent").any(|t| dentro(t, "texture").next().is_some()) {
                alfa = Alfa::Si;
            }
        }
        let foto = foto.or_else(|| e.foto_del_material(&nombre));
        if foto.is_some() {
            color = [1.0; 4];
        }
        let r = (!nombre.to_lowercase().contains("outline")).then(|| e.material(nombre, color, foto, alfa));
        self.hechos.insert(url.to_owned(), r);
        r
    }

    fn malla(&mut self, instancia: N<'a>, nodo: N<'a>, e: &mut Escena) -> Option<()> {
        let mut geo = self.ir(instancia.attribute("url"))?;
        let mut a = self.sitio(nodo);
        let mut piel = None;
        if geo.tag_name().name() == "controller" {
            let s = hijo(geo, "skin")?;
            geo = self.ir(s.attribute("source"))?;
            piel = Some(s);
        }
        let m = hijo(geo, "mesh")?;
        let entrada = |n: N<'a>, que: &str| {
            let mut l: Vec<_> = hijos(n, "input").filter(|i| i.attribute("semantic") == Some(que)).collect();
            l.sort_by_key(|i| i.attribute("set").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0));
            l.first().map(|i| (i.attribute("source"), i.attribute("offset").and_then(|o| o.parse::<usize>().ok()).unwrap_or(0)))
        };
        let vertices = hijo(m, "vertices")?;
        let pos = self.fuente(entrada(vertices, "POSITION")?.0)?;
        let puntos: Vec<Vec3> = (0..pos.v.len() / pos.paso).map(|i| pos.v3(i)).collect();
        let mut base = Caras { pesos: vec![vec![]; puntos.len()], ..Default::default() };
        if let Some(s) = piel {
            let bsm = hijo(s, "bind_shape_matrix").map_or(Mat4::IDENTITY, |x| matriz(&nums(x)));
            let w = hijo(s, "vertex_weights")?;
            let (pesos, en_peso) = entrada(w, "WEIGHT")?;
            let pesos = self.fuente(pesos)?;
            let (articulaciones, en_hueso) = entrada(w, "JOINT")?;
            let nombres = self.ir(articulaciones)?;
            let nombres: Vec<&str> = nombres.children().find(|x| x.tag_name().name().ends_with("_array"))?.text()?.split_whitespace().collect();
            let inversas = hijo(s, "joints").and_then(|j| self.fuente(entrada(j, "INV_BIND_MATRIX")?.0));
            let todos: Vec<N> = nodo.document().descendants().filter(|x| x.tag_name().name() == "node").collect();
            let raices: Vec<N> = hijos(instancia, "skeleton").filter_map(|x| self.ir(x.text().map(str::trim))).collect();
            let es = |x: &N, n: &str| x.attribute("sid") == Some(n) || x.attribute("id") == Some(n) || x.attribute("name") == Some(n);
            let mut l = vec![];
            for (i, n) in nombres.iter().enumerate() {
                let x = raices.iter().flat_map(|r| r.descendants()).find(|x| x.tag_name().name() == "node" && es(x, n)).or(todos.iter().copied().find(|x| es(x, n)));
                l.push(x.map(|x| {
                    let ibm = inversas.as_ref().map_or(Mat4::IDENTITY, |f| matriz(f.de(i)));
                    (self.hueso(x, e), self.sitio(x) * ibm * bsm)
                }));
            }
            let (cuantos, v) = (enteros(hijo(w, "vcount")?), enteros(hijo(w, "v")?));
            let paso = en_peso.max(en_hueso) + 1;
            let mut k = 0;
            let mut nuevos = vec![];
            for (i, n) in cuantos.into_iter().enumerate().take(puntos.len()) {
                let (mut suma, mut total) = (Vec3::ZERO, 0.0);
                for _ in 0..n.min(1000) {
                    let (Some(&h), Some(&p)) = (v.get(k + en_hueso), v.get(k + en_peso)) else { break };
                    k += paso;
                    let p = pesos.de(p)[0];
                    let Some(Some((h, m))) = l.get(h) else { continue };
                    base.pesos[i].push((*h, p));
                    suma += m.transform_point3(puntos[i]) * p;
                    total += p;
                    if nuevos.is_empty() {
                        a = *m;
                    }
                }
                nuevos.push(if total > 1e-6 { suma / total } else { a.transform_point3(puntos[i]) });
            }
            base.pos = nuevos;
            base.pos.resize(puntos.len(), Vec3::ZERO);
        } else {
            base.pos = puntos.iter().map(|p| a.transform_point3(*p)).collect();
            let mut p = Some(nodo);
            while let Some(x) = p.filter(|x| x.attribute("type") != Some("JOINT")) {
                p = x.parent().filter(|p| p.tag_name().name() == "node");
            }
            if let Some(h) = p {
                let h = self.hueso(h, e);
                base.pesos = vec![vec![(h, 1.0)]; puntos.len()];
            }
        }
        let gira = glam::Mat3::from_mat4(a);
        let gira = if gira.determinant().abs() > 1e-18 { gira.inverse().transpose() } else { gira };
        for t in m.children().filter(|x| ["triangles", "polylist", "polygons"].contains(&x.tag_name().name())) {
            let Some((_, en_v)) = entrada(t, "VERTEX") else { continue };
            let (uv, nor) = (entrada(t, "TEXCOORD"), entrada(t, "NORMAL"));
            let fuente = |x: &Option<(Option<&str>, usize)>| x.and_then(|x| Some((self.fuente(x.0)?, x.1)));
            let (uv, nor) = (fuente(&uv), fuente(&nor).or(entrada(vertices, "NORMAL").and_then(|x| Some((self.fuente(x.0)?, en_v)))));
            let paso = hijos(t, "input").filter_map(|i| i.attribute("offset")?.parse::<usize>().ok()).max().unwrap_or(0) + 1;
            let mut c = base.clone();
            let mut meter = |l: &[usize]| {
                for x in l.chunks_exact(paso) {
                    c.esquinas.push(x[en_v].min(u32::MAX as usize) as u32);
                    c.uv.extend(uv.as_ref().map(|(f, k)| (f.de(x[*k]), 1.0)).map(|(u, y)| [u[0], y - u.get(1).copied().unwrap_or(0.0)]));
                    c.nor.extend(nor.as_ref().map(|(f, k)| gira * f.v3(x[*k])));
                }
                c.cerrar();
            };
            for p in hijos(t, "p") {
                let l = enteros(p);
                match t.tag_name().name() {
                    "triangles" => l.chunks_exact(3 * paso).for_each(&mut meter),
                    "polygons" => meter(&l),
                    _ => {
                        let mut k = 0;
                        for n in hijo(t, "vcount").map(enteros).unwrap_or_default() {
                            let Some(x) = n.checked_mul(paso).and_then(|n| l.get(k..k + n)) else { break };
                            meter(x);
                            k += x.len();
                        }
                    }
                }
            }
            let simbolo = t.attribute("material");
            let url = dentro(instancia, "instance_material").find(|x| x.attribute("symbol") == simbolo).and_then(|x| x.attribute("target")).or(simbolo).unwrap_or("").to_owned();
            let m = self.material(&url, e);
            e.anadir(c, &[m], a.determinant() < 0.0);
        }
        Some(())
    }
}

pub fn leer(b: &[u8], e: &mut Escena) -> Result<()> {
    let t = String::from_utf8_lossy(b);
    let doc = Document::parse(t.trim_start_matches('\u{feff}')).context(NO)?;
    let ejes = match doc.descendants().find(|x| x.tag_name().name() == "up_axis").and_then(|x| x.text()).map(str::trim) {
        Some("Z_UP") => Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2),
        Some("X_UP") => Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2),
        _ => Mat4::IDENTITY,
    };
    let por_id = doc.descendants().filter_map(|x| Some((x.attribute("id")?, x))).collect();
    let mut l = Libro { por_id, sitios: HashMap::new(), huesos: HashMap::new(), hechos: HashMap::new(), ejes };
    let nodos: Vec<N> = doc.descendants().filter(|x| x.tag_name().name() == "node").collect();
    for n in nodos {
        for i in n.children().filter(|x| ["instance_geometry", "instance_controller"].contains(&x.tag_name().name())) {
            l.malla(i, n, e);
        }
    }
    Ok(())
}
