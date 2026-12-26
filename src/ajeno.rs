//! Modelos que no son del juego (.glb o .vrm): se colocan de pie, a su tamaño y mirando al frente, y los
//! bailes de las chibis se pasan a su esqueleto, aunque sus huesos se llamen y estén puestos de otra manera.

use crate::modelo::{Canal, Modelo, Propiedad};
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Quat, Vec3};
use serde_json::Value;
use std::{collections::HashMap, path::Path};

/// Lo que mide una uma normal, en las unidades de sus modelos.
const ALTURA: f32 = 1.6;
const POR_SEGUNDO: f32 = 30.0;
/// Los huesos con los que baila un modelo ajeno, del tronco a las puntas: así se llaman en el juego.
const HUESOS: [&str; 6] = ["Shoulder", "Arm", "Elbow", "Wrist", "Thigh", "Knee"];

/// `chibi`: una del juego, para sus bailes. Dice también si las medidas son de chibi.
pub fn cargar(ruta: &Path, mut chibi: Modelo) -> Result<(Modelo, bool)> {
    let mut m = Modelo::cargar(ruta)?;
    ensure!(!m.mallas.is_empty(), "Ese archivo no tiene ningún modelo");
    preparar_imagenes(&mut m, ruta)?;
    let sitio = |m: &Modelo, n: &str| m.nodos.iter().position(|x| x.nombre == n);
    let del_juego = ["Hip", "Chest", "Head", "Arm_L", "Elbow_R", "Thigh_L", "Knee_R"].iter().all(|n| sitio(&m, n).is_some());
    if del_juego {
        let (a, b) = (sitio(&m, "Hip").unwrap(), sitio(&chibi, "Hip").unwrap());
        let alto = |m: &Modelo, i: usize| m.postura(&[])[i].w_axis.y;
        let es_chibi = (0.7..1.4).contains(&(alto(&m, a) / alto(&chibi, b)));
        // Los programas de 3D pueden cambiar hacia dónde mira cada hueso: entonces no valen los mismos giros.
        let igual = chibi.nodos.iter().filter(|n| n.nombre.ends_with(['L', 'R'])).all(|n| sitio(&m, &n.nombre).is_none_or(|i| m.nodos[i].r.angle_between(n.r) < 0.05));
        if !igual {
            let pares = chibi.nodos.iter().enumerate().filter_map(|(j, n)| Some((sitio(&m, &n.nombre)?, j))).collect();
            pasar_bailes(&mut m, &mut chibi, &pares);
        } else if es_chibi {
            m.bailar_como(chibi);
        } else {
            m.bailar_como_chibi(chibi);
        }
        return Ok((m, es_chibi));
    }
    let suyos = huesos_de_vrm(ruta).unwrap_or_else(|| huesos_por_nombre(&m));
    let pares: HashMap<usize, usize> = suyos.iter().filter_map(|(n, &i)| Some((i, sitio(&chibi, n)?))).collect();
    let sabe_bailar = ["Hip", "Arm_L", "Arm_R", "Thigh_L", "Thigh_R"].iter().all(|n| suyos.contains_key(*n));
    colocar(&mut m, sabe_bailar.then_some(&suyos));
    // Sin un esqueleto que se entienda, sale quieto.
    pasar_bailes(&mut m, &mut chibi, &if sabe_bailar { pares } else { HashMap::new() });
    Ok((m, false))
}

/// De pie en el suelo, en el centro, mirando al frente y con la altura de una uma.
fn colocar(m: &mut Modelo, huesos: Option<&HashMap<String, usize>>) {
    let quieto = m.postura(&[]);
    let punto = |n: &str| huesos.and_then(|h| h.get(n)).map(|&i| quieto[i].w_axis.truncate());
    // De frente se tiene la izquierda hacia la X positiva. Los .vrm antiguos vienen de espaldas.
    let giro = match (punto("Arm_L"), punto("Arm_R")) {
        (Some(a), Some(b)) if (a - b).with_y(0.0).length() > 1e-5 => {
            let d = a - b;
            Quat::from_rotation_y(d.z.atan2(d.x))
        }
        _ => Quat::IDENTITY,
    };
    m.raiz = Mat4::from_quat(giro);
    let quieto = m.postura(&[]);
    let (mut a, mut b, mut v) = (Vec3::MAX, Vec3::MIN, vec![]);
    for x in &m.mallas {
        m.vertices(x, &quieto, &mut v);
        for p in v.chunks_exact(8) {
            let p = Vec3::new(p[0], p[1], p[2]);
            (a, b) = (a.min(p), b.max(p));
        }
    }
    let k = ALTURA / (b.y - a.y).max(1e-6);
    // El centro es el del cuerpo, no el de lo que lleve en la mano.
    let centro = huesos.map_or((a + b) / 2.0, |h| quieto[h["Hip"]].w_axis.truncate());
    m.raiz = Mat4::from_scale(Vec3::splat(k)) * Mat4::from_translation(-Vec3::new(centro.x, a.y, centro.z)) * m.raiz;
}

/// Convierte todos los bailes. `pares`: qué hueso del juego guía a cada uno de los suyos.
fn pasar_bailes(m: &mut Modelo, chibi: &mut Modelo, pares: &HashMap<usize, usize>) {
    let giro = |g: &Mat4| g.to_scale_rotation_translation().1.normalize();
    let (aqui, alli) = (m.postura(&[]), chibi.postura(&[]));
    let hijo_de = |i: usize| {
        // El que sigue en la cadena: del hombro al codo, del codo a la muñeca…
        let siguiente = m.orden.iter().copied().find(|&h| {
            let mut p = m.nodos[h].padre;
            while let Some(x) = p.filter(|x| *x != i && !pares.contains_key(x)) {
                p = m.nodos[x].padre;
            }
            pares.contains_key(&h) && h != i && p == Some(i)
        });
        siguiente.map(|h| (h, pares[&h]))
    };
    // Lo que hay que girar la postura de reposo de cada uno para que sea como la del juego: brazos en cruz o caídos.
    let mut ajuste: HashMap<usize, Quat> = HashMap::new();
    for &i in &m.orden {
        let Some(&j) = pares.get(&i) else { continue };
        let n = &chibi.nodos[j].nombre;
        let a = if HUESOS.iter().any(|h| n.starts_with(h)) && !n.starts_with("Wrist") {
            hijo_de(i).and_then(|(h, k)| {
                let (a, b) = (aqui[h].w_axis - aqui[i].w_axis, alli[k].w_axis - alli[j].w_axis);
                Some(Quat::from_rotation_arc(a.truncate().try_normalize()?, b.truncate().try_normalize()?))
            })
        } else if n.starts_with("Wrist") {
            let mut p = m.nodos[i].padre;
            while let Some(x) = p.filter(|x| !ajuste.contains_key(x)) {
                p = m.nodos[x].padre;
            }
            p.map(|p| ajuste[&p])
        } else {
            None
        };
        ajuste.insert(i, a.unwrap_or(Quat::IDENTITY));
    }
    // La cadera se mueve en proporción a lo largas que son sus piernas.
    let cadera = pares.iter().find(|(_, j)| chibi.nodos[**j].nombre == "Hip").map(|(&i, &j)| (i, j));
    let k = cadera.map_or(1.0, |(i, j)| aqui[i].w_axis.y / alli[j].w_axis.y.max(1e-6));
    // Las caras se cambian enseñando una u otra: valen tal cual para las que se llamen igual.
    let caras: HashMap<&str, usize> = m.nodos.iter().enumerate().map(|(i, n)| (n.nombre.as_str(), i)).collect();
    let mut hechas = HashMap::new();
    for (nombre, a) in &chibi.animaciones {
        let n = (a.duracion * POR_SEGUNDO).ceil() as usize + 1;
        let tiempos: Vec<f32> = (0..n).map(|x| (x as f32 / POR_SEGUNDO).min(a.duracion)).collect();
        let mut giros: HashMap<usize, Vec<glam::Vec4>> = pares.keys().map(|&i| (i, Vec::with_capacity(n))).collect();
        let mut mueve = vec![];
        for &t in &tiempos {
            let baila = chibi.postura(&[crate::modelo::Capa { nombre, tiempo: t, peso: 1.0 }]);
            // De arriba abajo: el giro de cada hueso se cuenta desde el de su padre, ya movido.
            let mut global = vec![Mat4::IDENTITY; m.nodos.len()];
            for &i in &m.orden {
                let padre = m.nodos[i].padre.map_or(m.raiz, |p| global[p]);
                let (mut r, mut t) = (m.nodos[i].r, m.nodos[i].t);
                if let Some(&j) = pares.get(&i) {
                    let cambio = giro(&baila[j]) * giro(&alli[j]).inverse();
                    r = (giro(&padre).inverse() * cambio * ajuste[&i] * giro(&aqui[i])).normalize();
                    giros.get_mut(&i).unwrap().push(r.into());
                    if cadera == Some((i, j)) {
                        let sitio = aqui[i].w_axis.truncate() + (baila[j].w_axis - alli[j].w_axis).truncate() * k;
                        t = padre.inverse().transform_point3(sitio);
                        mueve.push(t.extend(0.0));
                    }
                }
                global[i] = padre * Mat4::from_scale_rotation_translation(m.nodos[i].s, r, t);
            }
        }
        let canal = |nodo, propiedad, valores| Canal { nodo, propiedad, tiempos: tiempos.clone(), valores, escalon: false };
        let mut canales: Vec<Canal> = giros.into_iter().map(|(i, v)| canal(i, Propiedad::Girar, v)).collect();
        if let Some((i, _)) = cadera {
            canales.push(canal(i, Propiedad::Mover, mueve));
        }
        canales.extend(a.canales.iter().filter(|c| c.propiedad == Propiedad::Escalar).filter_map(|c| {
            let nodo = *caras.get(chibi.nodos[c.nodo].nombre.as_str())?;
            Some(Canal { nodo, propiedad: c.propiedad, tiempos: c.tiempos.clone(), valores: c.valores.clone(), escalon: c.escalon })
        }));
        hechas.insert(nombre.clone(), crate::modelo::Animacion { canales, duracion: a.duracion });
    }
    m.animaciones = hechas;
    m.que_no_falte_la_cara();
}

// -------------------------------------------------------------------- qué hueso es cada uno

/// Lo que lleva apuntado un .glb aparte de lo que entiende la biblioteca.
fn json_de(ruta: &Path) -> Option<Value> {
    let b = std::fs::read(ruta).ok()?;
    if !b.starts_with(b"glTF") {
        return serde_json::from_slice(&b).ok();
    }
    let n = u32::from_le_bytes(b.get(12..16)?.try_into().ok()?) as usize;
    serde_json::from_slice(b.get(20..20usize.checked_add(n)?)?).ok()
}

fn huesos_de_vrm(ruta: &Path) -> Option<HashMap<String, usize>> {
    let j = json_de(ruta)?;
    let mut l: HashMap<String, usize> = HashMap::new();
    if let Some(h) = j["extensions"]["VRM"]["humanoid"]["humanBones"].as_array() {
        l.extend(h.iter().filter_map(|x| Some((x["bone"].as_str()?.to_owned(), x["node"].as_u64()? as usize))));
    } else {
        let h = j["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"].as_object()?;
        l.extend(h.iter().filter_map(|(n, x)| Some((n.clone(), x["node"].as_u64()? as usize))));
    }
    let nodos = j["nodes"].as_array().map_or(0, |n| n.len());
    let mut r = HashMap::new();
    for (suyo, nuestro) in [("hips", "Hip"), ("spine", "Waist"), ("chest", "Chest"), ("neck", "Neck"), ("head", "Head")] {
        r.extend(l.get(suyo).map(|&i| (nuestro.to_owned(), i)));
    }
    for (lado, l1) in [("left", "L"), ("right", "R")] {
        for (suyo, nuestro) in [("Shoulder", "Shoulder"), ("UpperArm", "Arm"), ("LowerArm", "Elbow"), ("Hand", "Wrist"), ("UpperLeg", "Thigh"), ("LowerLeg", "Knee"), ("Foot", "Ankle")] {
            r.extend(l.get(&format!("{lado}{suyo}")).map(|&i| (format!("{nuestro}_{l1}"), i)));
        }
    }
    r.retain(|_, i| *i < nodos);
    (!r.is_empty()).then_some(r)
}

/// Mixamo, Blender, Unity, 3ds Max, MMD… cada uno llama a los huesos a su manera, pero se parecen.
fn huesos_por_nombre(m: &Modelo) -> HashMap<String, usize> {
    let mut r: HashMap<String, usize> = HashMap::new();
    let mut tronco = vec![];
    for &i in &m.orden {
        let Some((parte, lado)) = que_hueso(&m.nodos[i].nombre) else { continue };
        if parte == "Chest" {
            tronco.push(i);
            continue;
        }
        let n = if lado.is_empty() { parte.to_owned() } else { format!("{parte}_{lado}") };
        r.entry(n).or_insert(i);
    }
    if let (Some(&a), Some(&b)) = (tronco.first(), tronco.last()) {
        r.insert("Waist".into(), a);
        if a != b {
            r.insert("Chest".into(), b);
        }
    }
    r
}

fn que_hueso(nombre: &str) -> Option<(&'static str, &'static str)> {
    // «LeftUpLeg» → «left up leg», para no confundir trozos de palabras.
    let mut s = String::new();
    let mut antes = ' ';
    for c in nombre.rsplit(':').next()?.chars() {
        if c.is_uppercase() && antes.is_lowercase() || c.is_ascii_digit() != antes.is_ascii_digit() {
            s.push(' ');
        }
        s.extend(if c.is_alphanumeric() { c } else { ' ' }.to_lowercase());
        antes = c;
    }
    let p: Vec<&str> = s.split_whitespace().filter(|p| !["mixamorig", "bip", "j", "def", "org", "b", "bone", "c"].contains(p)).collect();
    let junto = p.concat();
    let hay = |l: &[&str]| l.iter().any(|x| junto.contains(x));
    let nada = ["twist", "roll", "ik", "pole", "target", "end", "nub", "tail", "ctrl", "helper", "adj", "skirt", "hair", "bust", "breast", "thumb", "index", "middle", "ring", "pinky", "little", "finger", "指", "捩", "ＩＫ", "先", "toe", "eye", "ear", "ribbon", "sleeve", "cloth", "袖", "髪"];
    if p.iter().any(|x| nada.contains(x)) || hay(&["twist", "finger", "thumb", "指", "捩", "ｉｋ", "髪", "袖", "headtop", "forearmroll", "skirt"]) {
        return None;
    }
    let lado = if p.iter().any(|x| ["l", "left"].contains(x)) || hay(&["left", "左"]) {
        "L"
    } else if p.iter().any(|x| ["r", "right"].contains(x)) || hay(&["right", "右"]) {
        "R"
    } else {
        ""
    };
    if lado.is_empty() {
        return Some((
            if hay(&["hips", "pelvis", "センター"]) || junto == "hip" {
                "Hip"
            } else if hay(&["spine", "chest", "上半身"]) {
                "Chest"
            } else if hay(&["neck"]) || junto == "首" {
                "Neck"
            } else if junto == "head" || junto == "頭" {
                "Head"
            } else {
                return None;
            },
            "",
        ));
    }
    Some((
        if hay(&["upleg", "upperleg", "thigh"]) || junto == "左足" || junto == "右足" {
            "Thigh"
        } else if hay(&["foot", "ankle", "足首"]) {
            "Ankle"
        } else if hay(&["calf", "knee", "shin", "leg", "ひざ"]) {
            "Knee"
        } else if hay(&["shoulder", "clavicle", "collar", "肩"]) {
            "Shoulder"
        } else if hay(&["forearm", "lowerarm", "elbow", "ひじ"]) {
            "Elbow"
        } else if hay(&["hand", "wrist", "手首"]) {
            "Wrist"
        } else if hay(&["arm", "腕"]) {
            "Arm"
        } else {
            return None;
        },
        lado,
    ))
}

// -------------------------------------------------------------------- texturas

/// Las texturas de un modelo cualquiera pueden ser enormes, faltar, o llevar en la transparencia otra cosa.
fn preparar_imagenes(m: &mut Modelo, ruta: &Path) -> Result<()> {
    const TOPE: u32 = 1024;
    let doc = json_de(ruta).context("Ese archivo está dañado")?;
    // Qué hace cada material con la transparencia, y su color.
    let vacio = vec![];
    let materiales = doc["materials"].as_array().unwrap_or(&vacio);
    let mut i = 0;
    let mut turno = vec![(false, 0); m.mallas.len()];
    for n in doc["nodes"].as_array().unwrap_or(&vacio) {
        let Some(malla) = n["mesh"].as_u64() else { continue };
        for p in doc["meshes"][malla as usize]["primitives"].as_array().unwrap_or(&vacio) {
            let Some(malla) = m.mallas.get_mut(i) else { break };
            i += 1;
            let cual = p["material"].as_u64().map(|x| x as usize);
            let mat = cual.and_then(|x| materiales.get(x));
            // Lo transparente va en el orden que diga el modelo: los brillos, encima del ojo.
            let cola = cual.and_then(|x| doc["extensions"]["VRM"]["materialProperties"][x]["renderQueue"].as_i64())
                .or(mat.and_then(|x| x["extensions"]["VRMC_materials_mtoon"]["renderQueueOffsetNumber"].as_i64()));
            turno[i - 1] = (malla.mezcla, cola.unwrap_or(0));
            let modo = mat.and_then(|x| x["alphaMode"].as_str()).unwrap_or("OPAQUE");
            let color = mat.map_or(&Value::Null, |x| &x["pbrMetallicRoughness"]["baseColorFactor"]);
            if malla.imagen.is_none() {
                let c = |k: usize| color[k].as_f64().unwrap_or(1.0).clamp(0.0, 1.0);
                let v = |k| (c(k).powf(1.0 / 2.2) * 255.0) as u8;
                malla.imagen = Some(m.imagenes.len());
                let alfa = if modo == "BLEND" { (c(3) * 255.0) as u8 } else { 255 };
                m.imagenes.push(crate::modelo::Imagen { ancho: 1, alto: 1, fuera: [10497; 2], corte: None, rgba: vec![v(0), v(1), v(2), alfa].into() });
            }
        }
    }
    let mut orden: Vec<_> = std::mem::take(&mut m.mallas).into_iter().zip(turno).collect();
    orden.sort_by_key(|x| x.1);
    m.mallas = orden.into_iter().map(|x| x.0).collect();
    for x in &mut m.imagenes {
        let mut rgba = std::mem::take(x.rgba.get_mut().unwrap());
        if let Some(corte) = x.corte {
            let corte = (corte * 255.0).ceil();
            rgba.chunks_exact_mut(4).for_each(|p| p[3] = if (p[3] as f32) < corte { 0 } else { 255 });
        }
        if x.ancho.max(x.alto) > TOPE {
            let foto = image::RgbaImage::from_raw(x.ancho, x.alto, rgba).context("Ese archivo está dañado")?;
            let k = TOPE as f32 / x.ancho.max(x.alto) as f32;
            (x.ancho, x.alto) = (((x.ancho as f32 * k) as u32).max(1), ((x.alto as f32 * k) as u32).max(1));
            rgba = image::imageops::thumbnail(&foto, x.ancho, x.alto).into_raw();
        }
        *x.rgba.get_mut().unwrap() = rgba;
    }
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_conocen_los_huesos() {
        for (n, r) in [
            ("mixamorig:LeftUpLeg", Some(("Thigh", "L"))),
            ("mixamorig:RightLeg", Some(("Knee", "R"))),
            ("mixamorig:Spine2", Some(("Chest", ""))),
            ("mixamorig:LeftHandIndex1", None),
            ("mixamorig:HeadTop_End", None),
            ("J_Bip_L_UpperArm", Some(("Arm", "L"))),
            ("J_Bip_C_Hips", Some(("Hip", ""))),
            ("Bip001 R Forearm", Some(("Elbow", "R"))),
            ("upper_arm.L", Some(("Arm", "L"))),
            ("DEF-shin.R", Some(("Knee", "R"))),
            ("左ひじ", Some(("Elbow", "L"))),
            ("右足首", Some(("Ankle", "R"))),
            ("左足", Some(("Thigh", "L"))),
            ("上半身2", Some(("Chest", ""))),
            ("LeftToeBase", None),
            ("Hair_L_01", None),
        ] {
            assert_eq!(que_hueso(n), r, "{n}");
        }
    }
}

#[cfg(test)]
mod pruebas_con_modelos {
    use super::*;
    use crate::modelo::Capa;

    /// AJENOS: el original y, detrás, el mismo con otro esqueleto. Tienen que bailar igual.
    #[test]
    #[ignore = "necesita los modelos sacados del juego"]
    fn bailan_igual() {
        let l: Vec<String> = std::env::var("AJENOS").unwrap().split('|').map(str::to_owned).collect();
        let chibi = || Modelo::cargar(Path::new(&l[0])).unwrap();
        let (uno, _) = cargar(Path::new(&l[1]), chibi()).unwrap();
        for otro in &l[2..] {
            let (mut dos, _) = cargar(Path::new(otro), chibi()).unwrap();
            // Se les da a todos la misma altura, y esta es más baja.
            let alto = |m: &Modelo, n: &[&str]| m.postura(&[])[m.nodos.iter().position(|x| n.contains(&x.nombre.as_str())).unwrap()].w_axis.y;
            let hip = huesos_de_vrm(Path::new(otro)).map_or("mixamorig:Hips".into(), |h| dos.nodos[h["Hip"]].nombre.clone());
            dos.escala = alto(&uno, &["Hip"]) / alto(&dos, &[&hip]);
            let (mut peor, mut suma, mut n) = (0f32, 0.0, 0);
            for nombre in uno.animaciones.keys() {
                for t in [0.3, 1.1, 2.3] {
                    let c = [Capa { nombre, tiempo: t, peso: 1.0 }];
                    let (a, b) = (uno.postura(&c), dos.postura(&c));
                    for (x, y) in uno.mallas.iter().zip(&dos.mallas) {
                        let (mut v, mut w) = (vec![], vec![]);
                        uno.vertices(x, &a, &mut v);
                        dos.vertices(y, &b, &mut w);
                        for (p, q) in v.chunks(8).zip(w.chunks(8)) {
                            let d = Vec3::from_slice(p).distance(Vec3::from_slice(q));
                            (peor, suma, n) = (peor.max(d), suma + d, n + 1);
                        }
                    }
                }
            }
            println!("{otro}: media {:.4}, peor {peor:.4}, {} bailes", suma / n as f32, uno.animaciones.len());
            assert!(suma / (n as f32) < 0.06);
        }
    }
}
