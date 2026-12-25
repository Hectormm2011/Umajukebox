//! Peticiones web con el cifrado que ya trae Windows.

use anyhow::{Result, anyhow};
use serde_json::Value;
use std::{sync::LazyLock, time::Duration};
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig, TlsProvider},
};

pub static WEB: LazyLock<Agent> = LazyLock::new(|| {
    Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
        .build()
        .into()
});

pub fn descargar(url: &str) -> Result<Vec<u8>> {
    let mut r = WEB.get(url).call()?;
    if !r.status().is_success() {
        return Err(anyhow!("{} al pedir la imagen", r.status()));
    }
    Ok(r.body_mut().with_config().limit(20 << 20).read_to_vec()?)
}

/// Todos los valores que cuelgan de `clave`, estén donde estén.
pub fn buscar<'a>(v: &'a Value, clave: &str, salida: &mut Vec<&'a Value>) {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                if k == clave {
                    salida.push(x);
                } else {
                    buscar(x, clave, salida);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| buscar(x, clave, salida)),
        _ => {}
    }
}

pub fn primero<'a>(v: &'a Value, clave: &str) -> Option<&'a Value> {
    let mut s = vec![];
    buscar(v, clave, &mut s);
    s.first().copied()
}

pub fn codificar(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn descodificar(s: &str) -> String {
    let b = s.as_bytes();
    let (mut r, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        if let Some(h) = hex {
            r.push(h);
            i += 3;
        } else {
            r.push(if b[i] == b'+' { b' ' } else { b[i] });
            i += 1;
        }
    }
    String::from_utf8_lossy(&r).into_owned()
}

/// El valor de un parámetro de una dirección web.
pub fn parametro(url: &str, nombre: &str) -> Option<String> {
    let consulta = url.split_once('?')?.1.split('#').next()?;
    consulta.split('&').find_map(|p| p.split_once('=').filter(|(k, _)| *k == nombre).map(|(_, v)| descodificar(v)))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn direcciones() {
        assert_eq!(codificar("ウ a&b"), "%E3%82%A6%20a%26b");
        assert_eq!(descodificar(&codificar("ウマ娘 100%&=")), "ウマ娘 100%&=");
        assert_eq!(descodificar("%zz%4"), "%zz%4");
        assert_eq!(parametro("https://x/watch?v=abc&list=L1#t", "list").as_deref(), Some("L1"));
        assert_eq!(parametro("https://x/watch", "v"), None);
    }
}
