use super::{Cerca, NO, empaquetar, sin_por_ciento};
use anyhow::{Context, Result, ensure};
use base64::Engine;
use serde_json::{Value, json};

fn traer(uri: &str, cerca: &Cerca) -> Result<Vec<u8>> {
    if let Some(d) = uri.strip_prefix("data:") {
        let (_, d) = d.split_once(";base64,").context(NO)?;
        return base64::engine::general_purpose::STANDARD.decode(d.trim()).context(NO);
    }
    let falta = || format!("Falta un archivo del modelo: {}", sin_por_ciento(uri));
    std::fs::read(cerca.buscar(uri).with_context(falta)?).with_context(falta)
}

pub fn juntar(b: &[u8], cerca: &Cerca) -> Result<Vec<u8>> {
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    let mut j: Value = serde_json::from_slice(b).context(NO)?;
    ensure!(j["asset"]["version"].as_str().is_some_and(|v| v.starts_with('2')), NO);
    let (mut bin, mut desde) = (vec![], vec![]);
    for x in j["buffers"].as_array().into_iter().flatten() {
        bin.resize(usize::next_multiple_of(bin.len(), 4), 0);
        desde.push(bin.len());
        bin.extend(traer(x["uri"].as_str().context(NO)?, cerca)?);
    }
    for v in j["bufferViews"].as_array_mut().into_iter().flatten() {
        let i = v["buffer"].as_u64().context(NO)? as usize;
        v["byteOffset"] = json!(v["byteOffset"].as_u64().unwrap_or(0) as usize + desde.get(i).context(NO)?);
        v["buffer"] = json!(0);
    }
    let mut nuevas = vec![];
    let ya = j["bufferViews"].as_array().map_or(0, Vec::len);
    for x in j["images"].as_array_mut().into_iter().flatten() {
        let Some(uri) = x["uri"].as_str().map(str::to_owned) else { continue };
        let foto = traer(&uri, cerca)?;
        bin.resize(usize::next_multiple_of(bin.len(), 4), 0);
        nuevas.push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": foto.len()}));
        let tipo = if foto.starts_with(b"\xFF\xD8") { "image/jpeg" } else { "image/png" };
        *x = json!({"mimeType": tipo, "bufferView": ya + nuevas.len() - 1});
        bin.extend(foto);
    }
    bin.resize(usize::next_multiple_of(bin.len(), 4), 0);
    if !nuevas.is_empty() {
        let mut l = j["bufferViews"].as_array().cloned().unwrap_or_default();
        l.extend(nuevas);
        j["bufferViews"] = json!(l);
    }
    j["buffers"] = json!([{"byteLength": bin.len()}]);
    empaquetar(&j, &bin)
}
