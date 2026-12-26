#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accesos;
mod ajeno;
mod app;
mod amigos;
mod cancion;
mod comprimidos;
mod despensa;
mod dibujo;
mod extensiones;
mod hca;
mod idiomas;
mod imagenes;
mod letras;
mod mods;
mod letrero;
mod locales;
mod medios;
mod modelo;
mod motor;
mod novedades;
mod preparar;
mod red;
mod romaji;
mod reproductor;
mod spotify;
mod tela;
mod youtube;

use std::path::PathBuf;
use windows::{
    Win32::UI::{
        Shell::ShellExecuteW,
        WindowsAndMessaging::{MB_ICONERROR, MessageBoxW, SW_SHOWNORMAL},
    },
    core::{HSTRING, w},
};

pub fn abrir_web(url: &str) {
    if url.starts_with("https://") {
        unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL) };
    }
}

/// La carpeta donde está `modelos/`: la del programa o una de las que la contienen.
fn carpeta_base() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let sirve = |d: &std::path::Path| ["global", "jp"].iter().any(|j| d.join("modelos").join(j).join("jukebox/datos.json").exists());
    exe.ancestors().skip(1).map(PathBuf::from).chain(std::env::current_dir().ok()).find(|d| sirve(d))
}

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--reproductor") {
        if let Err(e) = reproductor::ejecutar(args.get(1).map(PathBuf::from).unwrap_or_default(), args.get(2).map(PathBuf::from).unwrap_or_default()) {
            eprintln!("reproductor: {e:#}");
        }
        return;
    }
    let instalada = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)).filter(|d| preparar::hay_extractor(d));
    if args.first().is_some_and(|a| a == "--limpiar") {
        if let Some(d) = instalada {
            preparar::limpiar(&d);
        }
        return;
    }
    if args.first().is_some_and(|a| a == "--renovar") {
        if let Some(d) = instalada {
            preparar::quitar_lo_antiguo(&d);
        }
        return;
    }
    let pide = |que: &str| args.iter().any(|a| a == que);
    // Donde está el código, los datos se rehacen solo si se pide.
    let casa = instalada.clone().or_else(|| carpeta_base().filter(|d| pide("--preparar") && preparar::extractor(d).is_some()));
    if let Some(d) = casa
        && (pide("--preparar") || !pide("--igualmente") && (!preparar::esta_listo(&d) || !preparar::estrenada(&d) && !pide("--datos")))
    {
        if let Err(e) = preparar::ejecutar(d, pide("--solo")) {
            unsafe { MessageBoxW(None, &HSTRING::from(e), w!("Umajukebox"), MB_ICONERROR) };
        }
        return;
    }
    // Solo para pruebas: un archivo con acciones y su momento; ver App::guion.
    let guion = args.iter().position(|a| a == "--guion").and_then(|i| args.get(i + 1)).map(PathBuf::from);
    // También para pruebas: que no toquen el historial de verdad.
    let datos = args.iter().position(|a| a == "--datos").and_then(|i| args.get(i + 1)).map(PathBuf::from);
    if let Err(e) = arrancar(guion, datos) {
        eprintln!("{e}");
        unsafe { MessageBoxW(None, &HSTRING::from(e), w!("Umajukebox"), MB_ICONERROR) };
    }
}

fn arrancar(guion: Option<PathBuf>, datos: Option<PathBuf>) -> Result<(), String> {
    let base = carpeta_base().ok_or(
        "No encuentro los modelos de la caja de música.\n\nHay que sacarlos una vez del juego con:\npython extraer_modelos.py --para-la-app",
    )?;
    let icono = ["global", "jp"].map(|j| base.join("modelos").join(j).join("jukebox/mapas/home_jacket_icon_l_0000.png"));
    let icono = icono.iter().find(|r| r.exists()).unwrap_or(&icono[0]).clone();
    if preparar::hay_extractor(&base) && datos.is_none() {
        let (b, i) = (base.clone(), icono.clone());
        std::thread::spawn(move || accesos::poner_icono(&b, &i).inspect_err(|e| eprintln!("icono: {e:#}")));
    }
    let icono = image::open(icono).map(|i| {
        let i = i.to_rgba8();
        egui::IconData { width: i.width(), height: i.height(), rgba: i.into_raw() }
    });
    let opciones = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(icono.unwrap_or_default())
            .with_title("Umajukebox")
            .with_inner_size([584.0, 840.0])
            .with_min_inner_size([320.0, 460.0]),
        renderer: eframe::Renderer::Glow,
        depth_buffer: 24,
        multisampling: 4,
        ..Default::default()
    };
    eframe::run_native("Umajukebox", opciones, Box::new(move |cc| Ok(Box::new(app::App::nueva(cc, base, datos, guion).map_err(|e| format!("{e:#}"))?))))
        .map_err(|e| format!("No se pudo abrir la ventana: {e}"))
}
