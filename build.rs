//! `enlace/` tiene los índices de cuatro librerías de Windows que Rust no trae y que
//! hacen falta para compilar sin Visual Studio. Salen del paquete winapi (MIT/Apache-2.0).
fn main() {
    println!("cargo:rerun-if-changed=enlace");
    println!("cargo:rustc-link-search=native={}/enlace", std::env::var("CARGO_MANIFEST_DIR").unwrap());
}
