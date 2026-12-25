"""Crea Umajukebox.msi, para instalar la app en otro PC sin nada más.

  .venv\\Scripts\\python crear_instalador.py

No lleva modelos ni canciones, que son del juego: la app los lee del Umamusume que tenga instalado cada
uno. Para los modelos lleva el extractor con su propio Python.
"""
import ctypes
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import uuid
import zipfile
from ctypes import wintypes
from pathlib import Path

RAIZ = Path(__file__).resolve().parent
OBRA = RAIZ / "target" / "instalador"
MSI = RAIZ / "Umajukebox.msi"
FAMILIA = uuid.UUID("5b7f2c1e-6a0d-4b7e-9d0a-3f1f7a2e4c55")  # la misma en todas las versiones
PAQUETES = ["UnityPy", "PIL", "numpy", "numpy.libs", "apsw", "archspec", "astc_encoder", "attr", "attrs", "brotli.py",
            "_brotli.cp313-win_amd64.pyd", "etcpak", "fmod_toolkit", "fsspec", "lz4", "pyfmodex", "texture2ddecoder", "tpk_ar"]
SOBRA = re.compile(r"(^|/)(tests?|__pycache__|testing/tests|f2py|include|idlelib|tkinter|turtledemo|ensurepip|site-packages|"
                   r"lib2to3|venv|pydoc_data)(/|$)|\.(pyi|h|c|lib|a|pxd|pyx|exe|pdb)$")
LICENCIAS = """Umajukebox usa programas de otras personas, cada uno con su licencia:

- Python: python\\LICENSE.txt
- Las librerías de Python: carpetas *.dist-info de `paquetes`
- Las librerías de Rust: rust.txt
- El diccionario japonés IPADIC: ipadic.txt
- WebView2Loader.dll: es de Microsoft, y va en su paquete WebView2 SDK

Umamusume: Pretty Derby es de Cygames, Inc. Este programa no está hecho ni avalado por ellos.
"""


def version() -> str:
    return re.search(r'^version = "([\d.]+)"', (RAIZ / "Cargo.toml").read_text("utf-8"), re.M)[1]


def compilado(origen: Path) -> bytes:
    import importlib._bootstrap_external as b
    codigo = compile(origen.read_bytes(), origen.name, "exec", dont_inherit=True, optimize=0)
    return b._code_to_hash_pyc(codigo, b"\0" * 8, False)  # sin comprobar: no depende de la fecha


def preparar():
    shutil.rmtree(OBRA, ignore_errors=True)
    f = OBRA / "archivos"
    e = f / "extractor"
    e.mkdir(parents=True)
    exe = RAIZ / "target/x86_64-pc-windows-gnullvm/release"
    shutil.copy2(exe / "umajukebox.exe", f / "Umajukebox.exe")
    shutil.copy2(RAIZ / "WebView2Loader.dll", f)
    for n in ("extraer_modelos.py", "hca.py", "desfases.json", "traducciones_en.json", "nombres_jp.json"):
        shutil.copy2(RAIZ / n, e)
    base = Path(sys.base_prefix)
    for n in ("python.exe", "python3.dll", "python313.dll", "vcruntime140.dll", "vcruntime140_1.dll"):
        shutil.copyfile(base / n, e / n)
    shutil.copyfile(Path(os.environ["SystemRoot"]) / "System32/msvcp140.dll", e / "msvcp140.dll")
    (e / "DLLs").mkdir()
    for d in (base / "DLLs").iterdir():
        if d.suffix in (".pyd", ".dll") and not re.search("tcl|tk|_tkinter|_test|winsound", d.name):
            shutil.copyfile(d, e / "DLLs" / d.name)
    lib = base / "Lib"
    with zipfile.ZipFile(e / "python313.zip", "w", zipfile.ZIP_STORED) as z:  # ya lo comprime el instalador
        for p in sorted(lib.rglob("*.py")):
            r = p.relative_to(lib).as_posix()
            if not SOBRA.search(r):
                z.writestr(zipfile.ZipInfo(r + "c"), compilado(p))
    # Rutas fijas: ni mira el Python que haya en el PC ni sus variables.
    (e / "python313._pth").write_text("python313.zip\nDLLs\npaquetes\n.\n", "utf-8")
    suyos = Path(__import__("numpy").__file__).parent.parent
    for n in [*PAQUETES, *(x.name for x in suyos.glob("*.dist-info") if not x.name.startswith("pip-"))]:
        o = suyos / n
        for p in [o] if o.is_file() else sorted(o.rglob("*")):
            r = p.relative_to(suyos).as_posix()
            if p.is_dir() or SOBRA.search(r) or (".dist-info/" in r and not re.search(r"(?i)METADATA$|licen|copying|notice", r)):
                continue
            d = e / "paquetes" / r
            d.parent.mkdir(parents=True, exist_ok=True)
            if p.suffix == ".py":
                d.with_suffix(".pyc").write_bytes(compilado(p))
            else:
                shutil.copyfile(p, d)
    lic = e / "licencias"
    (lic / "python").mkdir(parents=True)
    shutil.copyfile(base / "LICENSE.txt", lic / "python" / "LICENSE.txt")
    shutil.copyfile(RAIZ / "japones/IPADIC-COPYING.txt", lic / "ipadic.txt")
    shutil.copyfile(RAIZ / "LICENSE", f / "LICENSE.txt")
    (lic / "rust.txt").write_text(licencias_de_rust(), "utf-8-sig")
    (lic / "LEEME.txt").write_text(LICENCIAS, "utf-8-sig")
    dibujar_icono(OBRA / "icono.ico")
    return f


def licencias_de_rust() -> str:
    cargo = Path.home() / ".cargo/bin/cargo.exe"
    orden = [cargo, "metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-gnullvm"]
    datos = json.loads(subprocess.run(orden, cwd=RAIZ, capture_output=True, check=True).stdout)
    usados = {n["id"] for n in datos["resolve"]["nodes"]}
    textos = {}  # muchas comparten la misma, palabra por palabra
    for p in sorted(datos["packages"], key=lambda p: p["name"]):
        if p["id"] not in usados or not p["source"]:
            continue
        quien = f"{p['name']} {p['version']} ({p['license'] or 'ver su texto'})"
        suyas = [x for x in sorted(Path(p["manifest_path"]).parent.iterdir()) if x.is_file() and re.match(r"(?i)(licen[sc]e|copying|notice|unlicense)", x.name)]
        for t in [x.read_text("utf-8", "replace").strip() for x in suyas] or ["(sin archivo de licencia: " + (p["repository"] or p["name"]) + ")"]:
            textos.setdefault(t, []).append(quien)
    return ("\n\n" + "=" * 80 + "\n\n").join("\n".join(q) + "\n\n" + t for t, q in textos.items())


def dibujar_icono(ruta: Path):
    """Una caja de música sencilla, dibujada aquí."""
    from PIL import Image, ImageDraw
    i = Image.new("RGBA", (512, 512), (0, 0, 0, 0))
    d = ImageDraw.Draw(i)
    for caja, color in (((66, 20, 446, 500), (84, 44, 30)), ((88, 42, 424, 480), (64, 150, 255)), ((116, 70, 396, 460), (150, 40, 44)),
                        ((140, 94, 372, 440), (250, 250, 250))):
        x0, y0, x1, y1 = caja
        r = (x1 - x0) // 2
        d.ellipse((x0, y0, x1, y0 + 2 * r), fill=color)
        d.rounded_rectangle((x0, y0 + r, x1, y1), 24, fill=color)
    v = (110, 198, 14)
    d.ellipse((184, 322, 250, 376), fill=v)
    d.ellipse((276, 300, 342, 354), fill=v)
    d.rectangle((234, 180, 250, 350), fill=v)
    d.rectangle((326, 158, 342, 328), fill=v)
    d.polygon([(234, 180), (342, 156), (342, 200), (234, 224)], fill=v)
    i.save(ruta, sizes=[(n, n) for n in (16, 24, 32, 48, 64, 128, 256)])


# =============================================================================
#  El .msi: una base de datos de Windows Installer, escrita con su propia librería
# =============================================================================
msi = ctypes.WinDLL("msi")
H = wintypes.ULONG
msi.MsiOpenDatabaseW.argtypes = [wintypes.LPCWSTR, ctypes.c_void_p, ctypes.POINTER(H)]
msi.MsiCreateRecord.restype = H


def bien(codigo: int, que: str):
    if codigo:
        r = msi.MsiGetLastErrorRecord()
        t, n = ctypes.create_unicode_buffer(1000), wintypes.DWORD(1000)
        if r:
            msi.MsiFormatRecordW(H(0), H(r), t, ctypes.byref(n))
        raise RuntimeError(f"{que}: error {codigo} {t.value}")


class Base:
    def __init__(self, ruta: Path):
        self.h = H()
        bien(msi.MsiOpenDatabaseW(str(ruta), ctypes.c_void_p(3), ctypes.byref(self.h)), "crear el msi")

    def sql(self, orden: str, *filas):
        v = H()
        bien(msi.MsiDatabaseOpenViewW(self.h, orden, ctypes.byref(v)), orden)
        for fila in filas or [None]:
            r = H(0)
            if fila is not None:
                r = H(msi.MsiCreateRecord(len(fila)))
                for i, x in enumerate(fila, 1):
                    if isinstance(x, int):
                        bien(msi.MsiRecordSetInteger(r, i, x), orden)
                    elif isinstance(x, Path):
                        bien(msi.MsiRecordSetStreamW(r, i, str(x)), str(x))
                    elif x is not None:
                        bien(msi.MsiRecordSetStringW(r, i, x), orden)
            bien(msi.MsiViewExecute(v, r), f"{orden} {fila}")
            msi.MsiCloseHandle(r)
        msi.MsiViewClose(v)
        msi.MsiCloseHandle(v)

    def tabla(self, nombre: str, columnas: str, claves: int, filas: list):
        """columnas: «Nombre TIPO, ...»; las `claves` primeras identifican cada fila."""
        c = [x.strip().split(" ", 1) for x in columnas.split(",")]
        self.sql(f"CREATE TABLE `{nombre}` ({', '.join(f'`{n}` {t}' for n, t in c)} PRIMARY KEY {', '.join(f'`{n}`' for n, _ in c[:claves])})")
        if filas:
            self.sql(f"INSERT INTO `{nombre}` ({', '.join(f'`{n}`' for n, _ in c)}) VALUES ({', '.join('?' * len(c))})", *filas)

    def resumen(self, valores: dict):
        s = H()
        bien(msi.MsiGetSummaryInformationW(self.h, None, 20, ctypes.byref(s)), "resumen")
        for k, x in valores.items():
            n = isinstance(x, int)
            bien(msi.MsiSummaryInfoSetPropertyW(s, k, (2 if k == 1 else 3) if n else 30, x if n else 0, None, None if n else x), f"resumen {k}")
        bien(msi.MsiSummaryInfoPersist(s), "resumen")
        msi.MsiCloseHandle(s)

    def cerrar(self):
        bien(msi.MsiDatabaseCommit(self.h), "guardar")
        msi.MsiCloseHandle(self.h)


def guid(texto: str) -> str:
    return "{" + str(uuid.uuid5(FAMILIA, texto)).upper() + "}"


def empaquetar(carpeta: Path):
    archivos = sorted((p for p in carpeta.rglob("*") if p.is_file()), key=lambda p: (p.suffix.lower(), p.as_posix()))
    clave = lambda r: "f" + hashlib.sha1(r.encode()).hexdigest()[:20]
    ddf = [".Set CabinetNameTemplate=uma.cab", f'.Set DiskDirectoryTemplate="{OBRA}"', ".Set MaxDiskSize=0", ".Set Cabinet=on",
           ".Set Compress=on", ".Set CompressionType=LZX", ".Set CompressionMemory=21", ".OPTION EXPLICIT",
           f'.Set RptFileName="{OBRA / "cab.rpt"}"', f'.Set InfFileName="{OBRA / "cab.inf"}"']
    ddf[0:0] = []
    ddf.insert(0, ddf.pop(7))
    ddf += [f'"{p}" {clave(p.relative_to(carpeta).as_posix())}' for p in archivos]
    (OBRA / "uma.ddf").write_text("\n".join(ddf) + "\n", "mbcs")
    r = subprocess.run(["makecab", "/V1", "/F", str(OBRA / "uma.ddf")], capture_output=True, cwd=OBRA)
    if r.returncode:
        raise SystemExit(r.stdout.decode("mbcs", "replace")[-1500:])

    corto = {}  # nombres 8.3, únicos en cada carpeta

    def nombre(p: Path) -> str:
        n, ext = p.name, p.suffix[1:4].upper()
        if re.fullmatch(r"[A-Za-z0-9_]{1,8}(\.[A-Za-z0-9_]{1,3})?", n):
            return n
        s = corto.setdefault(p.parent, {})
        i = s[p] = len(s) + 1
        return f"_{i:x}".upper() + (f".{re.sub('[^A-Z0-9_]', '_', ext)}" if ext else "") + "|" + n

    dirs = {carpeta: "INSTALLDIR"}
    filas_dir = [("TARGETDIR", None, "SourceDir"), ("LocalAppDataFolder", "TARGETDIR", "."), ("Programas", "LocalAppDataFolder", "Programs"),
                 ("INSTALLDIR", "Programas", "UMAJUK~1|Umajukebox"), ("ProgramMenuFolder", "TARGETDIR", "."), ("DesktopFolder", "TARGETDIR", ".")]
    for d in sorted(p for p in carpeta.rglob("*") if p.is_dir()):
        dirs[d] = "d" + hashlib.sha1(d.relative_to(carpeta).as_posix().encode()).hexdigest()[:20]
        filas_dir.append((dirs[d], dirs[d.parent], nombre(d)))
    comp, fich, fc = [], [], []
    for i, p in enumerate(archivos, 1):
        r = p.relative_to(carpeta).as_posix()
        k = clave(r)
        comp.append(("c" + k, guid(r), dirs[p.parent], 256, None, k))
        fich.append((k, "c" + k, nombre(p), p.stat().st_size, None, None, 512, i))
        fc.append(("Todo", "c" + k))
    exe = clave("Umajukebox.exe")
    comp.append(("cAccesos", guid("accesos"), "INSTALLDIR", 256 | 4, None, "rAccesos"))
    fc.append(("Todo", "cAccesos"))

    v = version()
    MSI.unlink(missing_ok=True)
    b = Base(MSI)
    b.sql("CREATE TABLE `_Validation` (`Table` CHAR(32) NOT NULL, `Column` CHAR(32) NOT NULL, `Nullable` CHAR(4) NOT NULL, `MinValue` LONG, `MaxValue` LONG, "
          "`KeyTable` CHAR(255), `KeyColumn` SHORT, `Category` CHAR(32), `Set` CHAR(255), `Description` CHAR(255) PRIMARY KEY `Table`, `Column`)")
    b.tabla("Property", "Property CHAR(72) NOT NULL, Value LONGCHAR NOT NULL LOCALIZABLE", 1, [
        ("ProductName", "Umajukebox"), ("ProductVersion", v), ("Manufacturer", "Umajukebox"), ("ProductLanguage", "3082"),
        ("ProductCode", "{" + str(uuid.uuid4()).upper() + "}"), ("UpgradeCode", "{" + str(FAMILIA).upper() + "}"),
        ("ARPPRODUCTICON", "icono.ico"), ("ARPNOMODIFY", "1"),
        # Copiarlo todo siempre: si no, al actualizar da por buenas las DLL que ya hay y luego se van con la versión vieja.
        ("REINSTALLMODE", "amus"), ("SecureCustomProperties", "ANTERIOR;MASNUEVA")])
    b.tabla("Directory", "Directory CHAR(72) NOT NULL, Directory_Parent CHAR(72), DefaultDir CHAR(255) NOT NULL LOCALIZABLE", 1, filas_dir)
    b.tabla("Component", "Component CHAR(72) NOT NULL, ComponentId CHAR(38), Directory_ CHAR(72) NOT NULL, Attributes SHORT NOT NULL, Condition CHAR(255), KeyPath CHAR(72)", 1, comp)
    b.tabla("File", "File CHAR(72) NOT NULL, Component_ CHAR(72) NOT NULL, FileName CHAR(255) NOT NULL LOCALIZABLE, FileSize LONG NOT NULL, Version CHAR(72), Language CHAR(20), Attributes SHORT, Sequence LONG NOT NULL", 1, fich)
    b.tabla("Feature", "Feature CHAR(38) NOT NULL, Feature_Parent CHAR(38), Title CHAR(64) LOCALIZABLE, Description CHAR(255) LOCALIZABLE, Display SHORT, Level SHORT NOT NULL, Directory_ CHAR(72), Attributes SHORT NOT NULL", 1,
            [("Todo", None, "Umajukebox", None, 1, 1, "INSTALLDIR", 0)])
    b.tabla("FeatureComponents", "Feature_ CHAR(38) NOT NULL, Component_ CHAR(72) NOT NULL", 2, fc)
    b.tabla("Media", "DiskId SHORT NOT NULL, LastSequence LONG NOT NULL, DiskPrompt CHAR(64) LOCALIZABLE, Cabinet CHAR(255), VolumeLabel CHAR(32), Source CHAR(72)", 1,
            [(1, len(archivos), None, "#uma.cab", None, None)])
    b.tabla("Icon", "Name CHAR(72) NOT NULL, Data OBJECT NOT NULL", 1, [("icono.ico", OBRA / "icono.ico")])
    b.tabla("Shortcut", "Shortcut CHAR(72) NOT NULL, Directory_ CHAR(72) NOT NULL, Name CHAR(128) NOT NULL LOCALIZABLE, Component_ CHAR(72) NOT NULL, Target CHAR(72) NOT NULL, Arguments CHAR(255), Description CHAR(255) LOCALIZABLE, "
            "Hotkey SHORT, Icon_ CHAR(72), IconIndex SHORT, ShowCmd SHORT, WkDir CHAR(72)", 1,
            [(f"a{d}", d, "UMAJUK~1|Umajukebox", "cAccesos", f"[#{exe}]", None, None, None, "icono.ico", 0, 1, "INSTALLDIR")
             for d in ("ProgramMenuFolder", "DesktopFolder")])
    b.tabla("Registry", "Registry CHAR(72) NOT NULL, Root SHORT NOT NULL, Key CHAR(255) NOT NULL LOCALIZABLE, Name CHAR(255) LOCALIZABLE, Value LONGCHAR LOCALIZABLE, Component_ CHAR(72) NOT NULL", 1,
            [("rAccesos", 1, r"Software\Umajukebox", "Instalada", "#1", "cAccesos")])
    b.tabla("Upgrade", "UpgradeCode CHAR(38) NOT NULL, VersionMin CHAR(20), VersionMax CHAR(20), Language CHAR(255), Attributes LONG NOT NULL, Remove CHAR(255), ActionProperty CHAR(72) NOT NULL", 5,
            [("{" + str(FAMILIA).upper() + "}", "0.0.0", v, None, 256 | 512, None, "ANTERIOR"),
             ("{" + str(FAMILIA).upper() + "}", v, None, None, 2, None, "MASNUEVA")])
    # Al acabar se abre la app, que prepara sus datos; al desinstalar (no al actualizar), los quita. Al
    # actualizar se quita lo que sacaban las versiones antiguas y ya no se usa.
    b.tabla("CustomAction", "Action CHAR(72) NOT NULL, Type SHORT NOT NULL, Source CHAR(72), Target CHAR(255)", 1,
            [("Abrir", 18 + 192, exe, None), ("Limpiar", 18 + 64, exe, "--limpiar"), ("Renovar", 18 + 64 + 1024, exe, "--renovar")])
    pasos = [("FindRelatedProducts", 25), ("LaunchConditions", 100), ("ValidateProductID", 700), ("CostInitialize", 800), ("FileCost", 900),
             ("CostFinalize", 1000), ("MigrateFeatureStates", 1200), ("InstallValidate", 1400), ("InstallInitialize", 1500),
             ("RemoveExistingProducts", 1510), ("ProcessComponents", 1600), ("UnpublishFeatures", 1800), ("RemoveRegistryValues", 2600),
             ("RemoveShortcuts", 3200), ("RemoveFiles", 3500), ("CreateFolders", 3700), ("InstallFiles", 4000), ("CreateShortcuts", 4500),
             ("WriteRegistryValues", 5000), ("RegisterUser", 6000), ("RegisterProduct", 6100), ("PublishFeatures", 6300),
             ("PublishProduct", 6400), ("InstallFinalize", 6600)]
    b.tabla("LaunchCondition", "Condition CHAR(255) NOT NULL, Description CHAR(255) NOT NULL LOCALIZABLE", 1,
            [("VersionNT64 >= 603", "Umajukebox necesita Windows 10 u 11 de 64 bits. / Umajukebox needs 64-bit Windows 10 or 11."),
             ("NOT MASNUEVA", "Ya tienes una versión más nueva de Umajukebox. / A newer version of Umajukebox is already installed.")])
    sec = "Action CHAR(72) NOT NULL, Condition CHAR(255), Sequence SHORT"
    b.tabla("InstallExecuteSequence", sec, 1, [(a, None, n) for a, n in pasos] + [
        ("Limpiar", 'REMOVE="ALL" AND NOT UPGRADINGPRODUCTCODE', 3400), ("Renovar", "ANTERIOR", 4100), ("Abrir", "NOT Installed AND UILevel > 2", 6700)])
    b.tabla("InstallUISequence", sec, 1, [("FindRelatedProducts", None, 25), ("LaunchConditions", None, 100), ("CostInitialize", None, 800),
                                          ("FileCost", None, 900), ("CostFinalize", None, 1000), ("ExecuteAction", None, 1300)])
    b.tabla("AdminExecuteSequence", sec, 1, [(a, None, n) for a, n in pasos if a in (
        "CostInitialize", "FileCost", "CostFinalize", "InstallValidate", "InstallInitialize", "InstallFiles", "InstallFinalize")])
    b.sql("INSERT INTO `_Streams` (`Name`, `Data`) VALUES (?, ?)", ("uma.cab", OBRA / "uma.cab"))
    # 2 = comprimido, 8 = no pide permisos de administrador: se instala solo para quien lo abre
    b.resumen({1: 1252, 2: "Instalador de Umajukebox", 3: "Umajukebox", 4: "Umajukebox", 7: "x64;3082", 9: "{" + str(uuid.uuid4()).upper() + "}",
               14: 500, 15: 2 | 8, 18: "Umajukebox", 19: 2})
    b.cerrar()
    print(f"{MSI.name}: {MSI.stat().st_size / 1e6:.0f} MB, {len(archivos)} archivos, versión {v}")


if __name__ == "__main__":
    carpeta = OBRA / "archivos" if "--solo-empaquetar" in sys.argv else preparar()
    if "--solo-preparar" not in sys.argv:
        empaquetar(carpeta)
