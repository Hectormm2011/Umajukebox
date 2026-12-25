//! El icono de los accesos directos: el escudo que trae la caja de música del juego. Como es del juego, el
//! instalador no lo lleva: se saca de la copia de cada uno y se pone la primera vez que se abre la app.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use windows::{
    Win32::{
        System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READWRITE},
        UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHCNE_UPDATEITEM, SHCNF_PATHW, SHChangeNotify, SHGetKnownFolderPath, ShellLink},
    },
    core::{GUID, HSTRING, Interface},
};

/// Un .ico con la imagen en los tamaños que usa Windows.
fn a_ico(imagen: &image::RgbaImage) -> Result<Vec<u8>> {
    const LADOS: [u32; 6] = [16, 24, 32, 48, 64, 256];
    let (mut indice, mut datos) = (vec![0, 0, 1, 0, LADOS.len() as u8, 0], vec![]);
    for lado in LADOS {
        let mut png = std::io::Cursor::new(vec![]);
        image::imageops::resize(imagen, lado, lado, image::imageops::FilterType::Lanczos3).write_to(&mut png, image::ImageFormat::Png)?;
        let png = png.into_inner();
        let l = (lado % 256) as u8; // 256 se escribe 0
        indice.extend([l, l, 0, 0, 1, 0, 32, 0]);
        indice.extend((png.len() as u32).to_le_bytes());
        indice.extend(((6 + 16 * LADOS.len() + datos.len()) as u32).to_le_bytes());
        datos.extend(png);
    }
    indice.extend(datos);
    Ok(indice)
}

fn carpeta(cual: &GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(cual, KF_FLAG_DEFAULT, None).ok()?;
        let r = p.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(p.0 as _));
        r
    }
}

/// Solo si el acceso es de este programa y todavía no tiene ese icono.
fn cambiar(acceso: &Path, exe: &Path, ico: &Path) -> Result<bool> {
    let igual = |b: &[u16], p: &Path| {
        let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        String::from_utf16_lossy(&b[..n]).eq_ignore_ascii_case(&p.to_string_lossy())
    };
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let f: IPersistFile = l.cast()?;
        let ruta = HSTRING::from(acceso);
        f.Load(&ruta, STGM_READWRITE)?;
        let (mut b, mut n) = ([0u16; 1024], 0);
        l.GetPath(&mut b, std::ptr::null_mut(), 0)?;
        if !igual(&b, exe) {
            return Ok(false);
        }
        l.GetIconLocation(&mut b, &mut n)?;
        if igual(&b, ico) {
            return Ok(false);
        }
        l.SetIconLocation(&HSTRING::from(ico), 0)?;
        f.Save(&ruta, true)?;
        SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW, Some(ruta.as_ptr() as _), None);
        Ok(true)
    }
}

pub fn poner_icono(base: &Path, imagen: &Path) -> Result<()> {
    let ico = base.join("modelos/icono.ico").components().collect::<PathBuf>();
    if !ico.exists() {
        std::fs::write(&ico, a_ico(&image::open(imagen)?.to_rgba8())?).context("icono.ico")?;
    }
    let exe = std::env::current_exe()?;
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        for c in [&FOLDERID_Desktop, &FOLDERID_Programs] {
            let Some(a) = carpeta(c).map(|c| c.join("Umajukebox.lnk")).filter(|a| a.exists()) else { continue };
            if let Err(e) = cambiar(&a, &exe, &ico) {
                eprintln!("{}: {e:#}", a.display());
            }
        }
        CoUninitialize();
    }
    Ok(())
}

#[cfg(test)]
mod pruebas {
    #[test]
    fn el_ico_esta_bien_hecho() {
        let b = super::a_ico(&image::RgbaImage::from_pixel(100, 100, image::Rgba([9, 8, 7, 255]))).unwrap();
        for i in 0..6 {
            let e = &b[6 + i * 16..][..16];
            let n = |k: usize| u32::from_le_bytes(e[k..k + 4].try_into().unwrap()) as usize;
            let im = image::load_from_memory(&b[n(12)..][..n(8)]).unwrap();
            assert_eq!(im.width() % 256, e[0] as u32);
        }
    }
}
