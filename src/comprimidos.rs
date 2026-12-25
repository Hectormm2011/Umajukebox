//! Los .zip, .7z y .rar en los que vienen los mods. Lo que interesa se saca a archivos numerados, y su ruta
//! de dentro se da aparte: así una rara no puede escribir fuera, y tampoco importa lo larga que sea.

use anyhow::{Context, Result, anyhow, bail};
use std::{
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

/// Lo que se está dispuesto a sacar de todos juntos.
pub const TOPE: u64 = 4 << 30;
const NO: &str = "No he podido abrir ese archivo comprimido. Descomprímelo y arrastra aquí la carpeta";
const CLAVE: &str = "Ese archivo tiene contraseña. Descomprímelo y arrastra aquí la carpeta";
const GRANDE: &str = "Ese archivo es demasiado grande";

#[derive(Clone, Copy, PartialEq)]
pub enum Formato {
    Zip,
    SieteZ,
    Rar,
}

/// Por cómo empieza, se llame como se llame.
pub fn formato(cabeza: &[u8]) -> Option<Formato> {
    let es = |m: &[u8]| cabeza.starts_with(m);
    if es(b"PK\x03\x04") {
        Some(Formato::Zip)
    } else if es(b"7z\xBC\xAF\x27\x1C") {
        Some(Formato::SieteZ)
    } else if es(b"Rar!\x1A\x07") {
        Some(Formato::Rar)
    } else {
        None
    }
}

/// La segunda parte y las siguientes de un .rar partido: se leen al abrir la primera.
pub fn es_otra_parte(nombre: &str) -> bool {
    let n = nombre.to_lowercase();
    n.strip_suffix(".rar").and_then(|n| n.rsplit_once(".part")).and_then(|(_, k)| k.parse::<u32>().ok()).is_some_and(|k| k > 1)
}

/// Lo que se le deja escribir a un archivo de dentro.
struct Medido<'a> {
    en: File,
    queda: &'a mut u64,
}

impl Write for Medido<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if b.len() as u64 > *self.queda {
            return Err(io::Error::new(io::ErrorKind::FileTooLarge, GRANDE));
        }
        let n = self.en.write(b)?;
        *self.queda -= n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.en.flush()
    }
}

/// Saca a `en` los archivos cuya ruta de dentro acepte `quiero`, sin pasar de lo que `queda`.
pub fn sacar(de: &Path, que: Formato, en: &Path, queda: &mut u64, quiero: impl Fn(&str) -> bool) -> Result<Vec<(PathBuf, String)>> {
    std::fs::create_dir_all(en)?;
    let mut l: Vec<(PathBuf, String)> = vec![];
    let nuevo = |ruta: &str, l: &mut Vec<_>| -> io::Result<File> {
        let a = en.join(l.len().to_string());
        let f = File::create(&a)?;
        l.push((a, ruta.replace('\\', "/")));
        Ok(f)
    };
    match que {
        Formato::Zip => {
            let mut z = zip::ZipArchive::new(File::open(de)?).context(NO)?;
            for i in 0..z.len() {
                let mut e = z.by_index(i).map_err(|e| match e {
                    zip::result::ZipError::UnsupportedArchive(zip::result::ZipError::PASSWORD_REQUIRED) => anyhow!(CLAVE),
                    e => anyhow!(e).context(NO),
                })?;
                let ruta = e.name().to_owned();
                if !e.is_dir() && quiero(&ruta) {
                    let mut f = Medido { en: nuevo(&ruta, &mut l)?, queda };
                    io::copy(&mut e, &mut f).map_err(fallo)?;
                }
            }
        }
        Formato::SieteZ => {
            use sevenz_rust2::{ArchiveReader, Error, Password};
            let r = ArchiveReader::new_with_memory_limit(File::open(de)?, Password::empty(), 1 << 20).and_then(|mut z| {
                z.for_each_entries(|e, r| {
                    if !e.is_directory() && quiero(e.name()) {
                        let mut f = Medido { en: nuevo(e.name(), &mut l)?, queda };
                        io::copy(r, &mut f)?;
                    }
                    Ok(true)
                })
            });
            match r {
                Ok(()) => {}
                Err(Error::PasswordRequired | Error::MaybeBadPassword(_)) => bail!(CLAVE),
                Err(Error::Io(e, _)) => return Err(fallo(e)),
                // Sin la parte del cifrado, los que llevan contraseña dicen que no conocen ese método.
                Err(Error::UnsupportedCompressionMethod(m)) if m.contains("AES") => bail!(CLAVE),
                Err(e) => return Err(anyhow!("{e}").context(NO)),
            }
        }
        Formato::Rar => {
            use rar_reader::{Archive, Error, Limits, Unsupported};
            let como = |e: Error| match e {
                Error::Unsupported(Unsupported::EncryptedData | Unsupported::EncryptedHeaders) => anyhow!(CLAVE),
                Error::Output(e) => fallo(e),
                e => anyhow!("{e}").context(NO),
            };
            let mut z = Archive::open_path(de, Limits::default()).map_err(como)?;
            for i in 0..z.entries().len() {
                let e = &z.entries()[i];
                let ruta = e.name.clone();
                if e.is_file() && quiero(&ruta) {
                    let mut f = Medido { en: nuevo(&ruta, &mut l)?, queda };
                    z.extract(i, &mut f).map_err(como)?;
                }
            }
        }
    }
    Ok(l)
}

fn fallo(e: io::Error) -> anyhow::Error {
    if e.kind() == io::ErrorKind::FileTooLarge { anyhow!(GRANDE) } else { anyhow!(e).context(NO) }
}

/// Los primeros bytes de un archivo: casi todo se conoce por ellos.
pub fn cabeza(ruta: &Path) -> Vec<u8> {
    let mut b = vec![];
    let _ = File::open(ruta).and_then(|f| f.take(16).read_to_end(&mut b));
    b
}
