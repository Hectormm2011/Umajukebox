"""Extrae los modelos 3D de Uma Musume (Steam Global o JP) a archivos .glb.

Cada modelo se guarda con su malla, esqueleto, pesos y textura principal, listo
para abrir en Blender (Archivo > Importar > glTF 2.0).

Solo LEE los datos del juego; nunca escribe en su carpeta.

Ejemplos:
  python extraer_modelos.py --juego global --listar
  python extraer_modelos.py --juego global --tipo personajes --filtro 1001
  python extraer_modelos.py --juego global --tipo bailes    (chibis bailando)
  python extraer_modelos.py --juego global                  (todo)
  python extraer_modelos.py --tipo musica                   (las canciones en .ogg; necesita ffmpeg)
"""
from __future__ import annotations

import argparse
import collections
import csv
import io
import json
import os
import queue
import re
import shutil
import sqlite3
import struct
import subprocess
import sys
import threading
import time
import urllib.parse
import zlib
from concurrent.futures import FIRST_COMPLETED, ProcessPoolExecutor, as_completed, wait
from pathlib import Path

import apsw
import numpy as np
import UnityPy
from PIL import Image
from UnityPy.helpers.MeshHelper import MeshHandler

from hca import decodificar_hca

# --- Claves del juego (las mismas que publica el proyecto UmaViewer) ---------
CLAVE_BASE = bytes.fromhex("F170CEA4DFCEA3E1A5D8C70BD1")
CLAVES_INDICE = {
    "jp": bytes.fromhex("6D5B65336336632554712D73505363386D34377B356370233734532973433633"),
    "global": bytes.fromhex("36236B4C2A3921755226327625503F355D77586D4071385E4C3128742959372453"),
}
CLAVE_ASSETS = bytes.fromhex("532B4631E4A7B9473E7CFB")
CLAVE_AUDIO = 75923756697503
INICIO_CIFRADO = 256  # los primeros 256 bytes de cada asset van sin cifrar

TIPOS = {
    "personajes": r"3d/chara/(body|head|tail|attach|common)/",
    "chibis": r"3d/chara/mini/",
    "props": r"3d/chara/(prop|toonprop|richprop)/",
    "escenarios": r"(sourceresources/)?3d/(env|cutt)/",
    "efectos": r"(sourceresources/)?3d/effect/",
    "bailes": None,  # chibis montados con los bailes de la caja de música; ver tareas_de_bailes
    "jukebox": None,  # lo que usa la app Umajukebox: chibis de uniforme, la caja 3D y sus datos
    "musica": None,  # las canciones de la caja en .ogg (la app las lee del juego); ver extraer_musica
}
# "jukebox" y "musica" se piden aparte: son para la app
TIPOS_POR_DEFECTO = ["personajes", "chibis", "bailes", "props", "escenarios"]

ESCENARIO = re.compile(r"(?:sourceresources/)?3d/env/(\w+/\w+)/")  # p. ej. race/race10001

Asset = collections.namedtuple("Asset", "nombre hash clave")


# =============================================================================
#  Localizar el juego y leer su índice
# =============================================================================
def carpeta_persistent(ruta: Path) -> Path | None:
    """Acepta la carpeta del juego, la *_Data o la Persistent."""
    candidatas = [ruta, ruta / "Persistent"]
    if ruta.is_dir():
        candidatas += [d / "Persistent" for d in ruta.glob("*_Data")]
    return next((c for c in candidatas if (c / "meta").is_file() and (c / "dat").is_dir()), None)


def buscar_juegos() -> list[Path]:
    raices = [Path(r"C:\Program Files (x86)\Steam")]
    try:
        import winreg
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\Valve\Steam") as k:
            raices.append(Path(winreg.QueryValueEx(k, "SteamPath")[0]))
    except (ImportError, OSError):
        pass
    for raiz in list(raices):
        vdf = raiz / "steamapps" / "libraryfolders.vdf"
        if vdf.is_file():
            texto = vdf.read_text("utf-8", "replace")
            raices += [Path(p.replace("\\\\", "\\")) for p in re.findall(r'"path"\s+"([^"]+)"', texto)]
    raices += [Path(f"{u}:\\SteamLibrary") for u in "DEFG"]
    vistas, juegos = set(), []
    for raiz in raices:
        for d in sorted((raiz / "steamapps" / "common").glob("UmamusumePrettyDerby*")):
            p = carpeta_persistent(d)
            if p and (clave := os.path.normcase(p.resolve())) not in vistas:
                vistas.add(clave)
                juegos.append(p)
    return juegos


def abrir_indice(persistent: Path):
    """Devuelve (region, conexión) probando la clave de cada región."""
    uri = "file:" + urllib.parse.quote((persistent / "meta").as_posix()) + "?immutable=1"
    for region, clave in CLAVES_INDICE.items():
        final = bytes(b ^ CLAVE_BASE[i % len(CLAVE_BASE)] for i, b in enumerate(clave))
        con = apsw.Connection(uri, flags=apsw.SQLITE_OPEN_READONLY | apsw.SQLITE_OPEN_URI)
        try:
            con.pragma("cipher", "chacha20")
            con.pragma("hexkey", final.hex())
            con.execute("select 1 from a limit 1").fetchall()
            return region, con
        except (apsw.NotADBError, apsw.SQLError):
            con.close()
    raise SystemExit(f"No he podido leer el índice {persistent / 'meta'}: "
                     "puede que una actualización del juego haya cambiado la clave.")


def leer_indice(con) -> tuple[dict, dict]:
    assets, deps = {}, {}
    for n, h, e, d in con.execute("select n,h,e,d from a where n like '3d/%' "
                                  "or n like 'sourceresources/3d/%' or n='shader'"):
        assets[n] = Asset(n, h, e)
        if d:
            deps[n] = d.split(";")
    return assets, deps


def nombres_personajes(persistent: Path) -> dict[str, str]:
    """id de personaje -> nombre, si master.mdb se puede leer (es opcional)."""
    mdb = persistent / "master" / "master.mdb"
    try:
        con = sqlite3.connect("file:" + urllib.parse.quote(mdb.as_posix()) + "?mode=ro&immutable=1", uri=True)
        filas = con.execute('select "index", text from text_data where category=6').fetchall()
        con.close()
    except sqlite3.Error:
        return {}
    return {str(i): re.sub(r'[<>:"/\\|?*\x00-\x1f]', "", t).strip(" .") for i, t in filas}


# =============================================================================
#  Leer assets
# =============================================================================
def leer_asset(persistent: str, a: Asset) -> bytes | None:
    if a.nombre in (mods := _ctx.get("mods", {})):
        if datos := leer_mod(mods[a.nombre], a):
            return datos
        del mods[a.nombre]  # está roto: mejor el del juego que nada
    return leer_original(persistent, a)


def leer_original(persistent: str, a: Asset) -> bytes | None:
    try:
        return descifrar(np.fromfile(os.path.join(persistent, "dat", a.hash[:2], a.hash), np.uint8), a.clave)
    except FileNotFoundError:
        return None


def leer_mod(ruta: Path, a: Asset | None) -> bytes | None:
    """Un archivo del juego modificado, que puede venir sin cifrar o cifrado como el original."""
    datos = Path(ruta).read_bytes()
    for clave in (0, a.clave if a else 0):
        x = descifrar(np.frombuffer(datos, np.uint8).copy(), clave)
        try:
            if UnityPy.load(x).assets:
                return x
        except Exception:  # descifrado con lo que no es, puede fallar de cualquier manera
            pass
    return None


def esta_entero(ruta: str) -> bool:
    """Si mide lo que dice su cabecera: la firma, la versión, dos textos y el tamaño."""
    with open(ruta, "rb") as f:
        cabeza = f.read(128)
    partes = cabeza[12:].split(b"\0", 2)
    return len(partes) == 3 and len(partes[2]) >= 8 and int.from_bytes(partes[2][:8], "big") <= os.path.getsize(ruta)


def identificar_mods(lista: list, assets: dict[str, Asset]) -> list[str | None]:
    """Qué archivo del juego sustituye cada uno de un mod, dados como (dónde está, ruta dentro del mod). Cada
    cargador los nombra a su manera: con el código del juego, con la ruta entera, con el final de la ruta o de
    cualquier forma. En ese último caso se mira lo que llevan apuntado dentro."""
    codigos, finales = {}, collections.defaultdict(list)
    for a in assets.values():
        codigos[a.hash.lower()] = a
        finales[a.nombre.rsplit("/", 1)[-1]].append(a)

    def por_ruta(ruta: str) -> list[Asset]:
        """Los que pueden ser según cómo se llama."""
        partes = ruta.lower().replace("\\", "/").split("/")
        for final in dict.fromkeys((partes[-1], partes[-1].split(".")[0])):
            if final in codigos:
                return [codigos[final]]
            # Delante de la ruta del juego puede haber cualquier carpeta: la del mod, «assets», «PC-s»…
            for i in range(len(partes)):
                if a := assets.get("/".join((*partes[i:-1], final))):
                    return [a]
            if final in finales:
                return finales[final]
        return []

    def por_dentro(ruta: Path, candidatos: list[Asset]) -> str | None:
        for a in (*candidatos, None):
            if datos := leer_mod(ruta, a):
                nombres = [n for o in UnityPy.load(datos).objects if o.type.name == "AssetBundle"
                           for n in (o.read().m_Name, *(k for k, _ in o.read().m_Container))]
                quiza = [a for n in nombres for a in por_ruta(re.sub(r"\.(a|prefab|png|asset|mat|fbx)$", "", n.lower()))]
                return next((a.nombre for a in quiza if not candidatos or a in candidatos), None)
        return None

    r = []
    for en, ruta in lista:
        candidatos = por_ruta(ruta)
        try:
            if not esta_entero(en):
                r.append(None)
            else:
                r.append(candidatos[0].nombre if len(candidatos) == 1 else por_dentro(Path(en), candidatos))
        except Exception:  # un archivo raro no estropea los demás
            r.append(None)
    return r


def descifrar(datos: np.ndarray, clave: int) -> bytes:
    if clave and len(datos) > INICIO_CIFRADO:
        k = np.frombuffer((clave & (2**64 - 1)).to_bytes(8, "little"), np.uint8)
        toda = (np.frombuffer(CLAVE_ASSETS, np.uint8)[:, None] ^ k[None, :]).ravel()
        n = len(datos) - INICIO_CIFRADO
        datos[INICIO_CIFRADO:] ^= np.resize(np.roll(toda, -(INICIO_CIFRADO % len(toda))), n)
    return datos.tobytes()


class Paquete:
    """Un prefab y sus dependencias, con las referencias entre archivos resueltas."""

    def __init__(self, persistent: str, assets: list[Asset]):
        self.archivos, self.faltan = {}, []
        self.principal = None
        self._leidos, self._originales = {}, {}
        for a in assets:
            datos = leer_asset(persistent, a)
            if datos is None:
                self.faltan.append(a.nombre)
                continue
            for f in UnityPy.load(datos).assets:
                self.archivos[f.name.lower()] = f
                if self.principal is None:
                    self.principal = f
            if a.nombre in (mods := _ctx.get("mods", {})):
                # Los demás lo buscan con el nombre interno del original, que el del mod puede no tener.
                uno = next(iter(UnityPy.load(datos).assets), None)
                original = leer_original(persistent, a)
                for f in UnityPy.load(original).assets if original and uno else ():
                    suyo = next(x for x in self.archivos.values() if x.name == uno.name)
                    self.archivos.setdefault(f.name.lower(), suyo)
                    self._originales[suyo.name] = f

    def seguir(self, origen, pptr):
        """Objeto leído al que apunta un PPtr, o None. `origen` es su SerializedFile."""
        if not pptr or not pptr.m_PathID:
            return None
        f = origen
        if pptr.m_FileID:
            externo = origen.externals[pptr.m_FileID - 1].path.rsplit("/", 1)[-1].lower()
            f = self.archivos.get(externo)
        if f is None:
            return None
        clave = (f.name, pptr.m_PathID)
        if clave not in self._leidos:
            o = f.objects.get(pptr.m_PathID) or self._el_mismo(f, pptr.m_PathID)
            self._leidos[clave] = o and o.read()
        return self._leidos[clave]

    def _el_mismo(self, f, ident: int):
        """Un mod vuelto a montar con Unity numera sus objetos de otra manera: vale el que sea de la misma
        clase y se llame igual, o el único que haya de ella."""
        original = self._originales.get(f.name)
        if not original or ident not in original.objects:
            return None
        buscado = original.objects[ident]
        nombre = getattr(buscado.read(), "m_Name", "")
        iguales = [o for o in f.objects.values() if o.type == buscado.type]
        return next((o for o in iguales if nombre and getattr(o.read(), "m_Name", "") == nombre), iguales[0] if len(iguales) == 1 else None)


def imagen_de(tex) -> Image.Image:
    """La de la textura, o la que traiga un mod para ella."""
    if suya := _ctx.get("imagenes", {}).get(tex.m_Name.lower()):
        try:
            return Image.open(suya).convert("RGBA")
        except (OSError, Image.DecompressionBombError):
            pass
    return tex.image


def archivo_de(obj):
    return obj.object_reader.assets_file


# =============================================================================
#  Escritura de GLB.  Unity es zurdo y glTF diestro: se invierte el eje X.
# =============================================================================
class Glb:
    def __init__(self):
        self.bin = bytearray()
        self.j = {"asset": {"version": "2.0", "generator": "extraer_modelos.py"},
                  "scene": 0, "scenes": [{"nodes": []}], "nodes": [], "meshes": [], "skins": [],
                  "materials": [], "textures": [], "images": [],
                  "samplers": [{"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497}],
                  "accessors": [], "bufferViews": [], "buffers": []}

    def anadir(self, lista: str, valor) -> int:
        self.j[lista].append(valor)
        return len(self.j[lista]) - 1

    def vista(self, datos: bytes, destino=None) -> int:
        self.bin += b"\0" * (-len(self.bin) % 4)
        v = {"buffer": 0, "byteOffset": len(self.bin), "byteLength": len(datos)}
        if destino:
            v["target"] = destino
        self.bin += datos
        return self.anadir("bufferViews", v)

    def accesor(self, arr: np.ndarray, tipo: str, destino=None, limites=False, normalizado=False) -> int:
        comp = {"float32": 5126, "uint32": 5125, "uint16": 5123, "uint8": 5121}[arr.dtype.name]
        a = {"bufferView": self.vista(arr.tobytes(), destino), "componentType": comp,
             "count": len(arr), "type": tipo}
        if normalizado:
            a["normalized"] = True
        if limites:
            a["min"], a["max"] = arr.min(0).tolist(), arr.max(0).tolist()
        return self.anadir("accessors", a)

    def guardar(self, ruta: Path):
        self.j["buffers"] = [{"byteLength": len(self.bin)}]
        limpio = {k: v for k, v in self.j.items() if v != []}
        if not self.j["textures"]:
            limpio.pop("samplers")
        js = json.dumps(limpio, ensure_ascii=False, separators=(",", ":")).encode()
        js += b" " * (-len(js) % 4)
        cuerpo = bytes(self.bin) + b"\0" * (-len(self.bin) % 4)
        with escritura_segura(ruta) as f:
            f.write(struct.pack("<4sII", b"glTF", 2, 28 + len(js) + len(cuerpo)))
            f.write(struct.pack("<I4s", len(js), b"JSON") + js)
            f.write(struct.pack("<I4s", len(cuerpo), b"BIN\0") + cuerpo)


class escritura_segura:
    """Escribe en un temporal y renombra: un corte a medias no deja archivos rotos."""

    def __init__(self, ruta: Path):
        self.ruta, self.tmp = ruta, ruta.with_name(f"{ruta.name}.{os.getpid()}.tmp")

    def __enter__(self):
        self.ruta.parent.mkdir(parents=True, exist_ok=True)
        self.f = open(self.tmp, "wb")
        return self.f

    def __exit__(self, error, *_):
        self.f.close()
        if error:
            self.tmp.unlink(missing_ok=True)
        else:
            os.replace(self.tmp, self.ruta)


def columnas(datos, n: int, total: int, relleno=0.0) -> np.ndarray | None:
    """Convierte un canal de vértices en (total, n) float32."""
    if datos is None or len(datos) != total:
        return None
    a = np.asarray(datos, np.float32).reshape(total, -1)[:, :n]
    if a.shape[1] < n:
        a = np.hstack([a, np.full((total, n - a.shape[1]), relleno, np.float32)])
    return np.nan_to_num(a)


def unitarios(v: np.ndarray, defecto) -> np.ndarray:
    largo = np.linalg.norm(v, axis=1, keepdims=True)
    return np.where(largo > 1e-6, v / np.maximum(largo, 1e-6), np.float32(defecto)).astype(np.float32)


class Exportador:
    def __init__(self, paquete: Paquete, tarea: dict, shaders: dict, persistent: str):
        self.p, self.t, self.shaders, self.persistent = paquete, tarea, shaders, persistent
        self.g = Glb()
        self.nodos, self.mallas, self.materiales, self.texturas = {}, {}, {}, {}
        self.avisos = []
        # Se guardan todos: las cachés van por id(), que Python reutiliza en cuanto se suelta un objeto,
        # y una pieza acabaría con la textura de otra.
        self.paquetes, self.vivas = [], []

    # --- jerarquía ---
    def crear_nodos(self, fusion: dict[str, int]):
        """Crea los nodos del prefab. Los huesos que ya están en `fusion` (nombre -> nodo)
        no se duplican: lo que cuelga de ellos se engancha al nodo existente."""
        self.nodos, self.rutas = {}, {}
        trs = {pid: o.read() for pid, o in self.p.principal.objects.items()
               if o.type.name in ("Transform", "RectTransform")}
        self.por_objeto = {}
        for pid, t in trs.items():
            go = t.m_GameObject.read()
            ruta, x = [], t
            while x.m_Father.m_PathID in trs:
                ruta.append(x.m_GameObject.read().m_Name)
                x = trs[x.m_Father.m_PathID]
            ruta = "/".join(reversed(ruta))
            if ruta.rsplit("/", 1)[-1] in fusion:
                nodo = fusion[ruta.rsplit("/", 1)[-1]]
                self.nodos[pid] = self.por_objeto[t.m_GameObject.m_PathID] = self.rutas[ruta] = nodo
                continue
            r, s, q = t.m_LocalPosition, t.m_LocalScale, t.m_LocalRotation
            nodo = {"name": go.m_Name}
            if (r.x, r.y, r.z) != (0, 0, 0):
                nodo["translation"] = [-r.x, r.y, r.z]
            largo = (q.x**2 + q.y**2 + q.z**2 + q.w**2) ** 0.5
            if largo > 1e-6 and (q.x, q.y, q.z) != (0, 0, 0):
                nodo["rotation"] = [q.x / largo, -q.y / largo, -q.z / largo, q.w / largo]
            if (s.x, s.y, s.z) != (1, 1, 1):
                nodo["scale"] = [s.x, s.y, s.z]
            if not go.m_IsActive:
                nodo["extras"] = {"inactivo_en_el_juego": True}
            nodo = self.g.anadir("nodes", nodo)
            self.nodos[pid] = self.por_objeto[t.m_GameObject.m_PathID] = self.rutas[ruta] = nodo
        for pid, t in trs.items():
            hijos = [self.nodos[c.m_PathID] for c in t.m_Children if c.m_PathID in self.nodos
                     and self.nodos[c.m_PathID] not in fusion.values()]
            if hijos:
                self.g.j["nodes"][self.nodos[pid]].setdefault("children", []).extend(hijos)
            if self.nodos[pid] in fusion.values():
                continue
            if t.m_Father.m_PathID not in self.nodos:
                self.g.j["scenes"][0]["nodes"].append(self.nodos[pid])

    # --- mallas ---
    def leer_malla(self, malla):
        """Atributos (ya convertidos) e índices de cada submalla."""
        h = MeshHandler(malla)
        h.process()
        n = h.m_VertexCount
        pos = columnas(h.m_Vertices, 3, n)
        if not n or pos is None:
            return None
        g, espejo = self.g, np.float32([-1, 1, 1])
        attrs = {"POSITION": g.accesor(pos * espejo, "VEC3", 34962, limites=True)}
        nor = columnas(h.m_Normals, 3, n)
        if nor is not None:
            attrs["NORMAL"] = g.accesor(unitarios(nor * espejo, [0, 1, 0]), "VEC3", 34962)
            tan = columnas(h.m_Tangents, 4, n, 1.0)
            if tan is not None:
                xyz = unitarios(tan[:, :3] * espejo, [1, 0, 0])
                signo = np.where(tan[:, 3:] < 0, 1, -1).astype(np.float32)
                attrs["TANGENT"] = g.accesor(np.hstack([xyz, signo]), "VEC4", 34962)
        canal = 0
        for i in range(4):
            uv = columnas(getattr(h, f"m_UV{i}"), 2, n)
            if uv is not None:
                uv[:, 1] = 1 - uv[:, 1]
                attrs[f"TEXCOORD_{canal}"] = g.accesor(uv, "VEC2", 34962)
                canal += 1
        col = columnas(h.m_Colors, 4, n, 1.0)
        if col is not None:
            # Con "_" delante: el juego guarda aquí datos del contorno, no un color visible.
            c8 = np.clip(col * 255 + 0.5, 0, 255).astype(np.uint8)
            attrs["_COLOR_UNITY"] = g.accesor(c8, "VEC4", 34962, normalizado=True)

        ind = np.asarray(h.m_IndexBuffer or [], np.int64)
        ancho = 2 if h.m_Use16BitIndices else 4
        submallas = []
        for sm in malla.m_SubMeshes:
            if sm.topology != 0:
                self.avisos.append(f"{malla.m_Name}: submalla sin triángulos (topología {sm.topology})")
                submallas.append(None)
                continue
            ini = sm.firstByte // ancho
            tri = ind[ini:ini + sm.indexCount // 3 * 3] + (getattr(sm, "baseVertex", 0) or 0)
            if not len(tri):
                submallas.append(None)
                continue
            if tri.min() < 0 or tri.max() >= n:
                raise ValueError(f"índices fuera de rango en {malla.m_Name}")
            tri = tri.reshape(-1, 3)[:, ::-1].ravel()
            submallas.append(g.accesor(tri.astype(np.uint16 if n < 65535 else np.uint32), "SCALAR", 34963))
        if getattr(malla.m_Shapes, "channels", None):
            self.avisos.append(f"{malla.m_Name}: tiene blendshapes, no se exportan")
        return attrs, submallas, h, n

    def crear_piel(self, malla, huesos, h, n):
        """Accesores de huesos/pesos y la piel, o (None, None) si no está rigada."""
        bind = malla.m_BindPose
        joints = [self.nodos.get(b.m_PathID) if not b.m_FileID else None for b in huesos]
        idx = columnas(h.m_BoneIndices, 4, n)
        if not bind or len(joints) < len(bind) or idx is None:
            return None, None
        pesos = columnas(h.m_BoneWeights, 4, n)
        if pesos is None:
            pesos = np.tile(np.float32([1, 0, 0, 0]), (n, 1))
        suma = pesos.sum(1, keepdims=True)
        pesos = np.where(suma > 1e-6, pesos / np.maximum(suma, 1e-6), np.float32([1, 0, 0, 0])).astype(np.float32)
        idx = np.where(pesos > 0, idx, 0).astype(np.uint16)
        joints = joints[:len(bind)]
        if idx.max() >= len(joints):
            raise ValueError(f"hueso fuera de rango en {malla.m_Name}")
        if None in joints:
            if any(joints[i] is None for i in np.unique(idx[pesos > 0])):
                self.avisos.append(f"{malla.m_Name}: hay huesos que no están en el prefab")
            validos = [x for x in joints if x is not None]
            if not validos:
                return None, None
            # glTF no admite huesos repetidos ni nulos: se crean nodos de relleno
            for i, x in enumerate(joints):
                if x is None:
                    joints[i] = self.g.anadir("nodes", {"name": f"hueso_ausente_{i}"})
                    self.g.j["scenes"][0]["nodes"].append(joints[i])
        m = np.float32([[getattr(b, f"e{f}{c}") for c in range(4) for f in range(4)] for b in bind])
        m = m.reshape(-1, 4, 4)            # [hueso][columna][fila]
        m[:, 0, :] *= -1                   # S·M·S con S = diag(-1, 1, 1, 1)
        m[:, :, 0] *= -1
        ibm = self.g.accesor(m.reshape(-1, 16), "MAT4")
        piel = self.g.anadir("skins", {"joints": joints, "inverseBindMatrices": ibm})
        return {"JOINTS_0": self.g.accesor(idx, "VEC4", 34962),
                "WEIGHTS_0": self.g.accesor(pesos, "VEC4", 34962)}, piel

    # --- materiales ---
    def textura(self, tex, modo: str) -> tuple[int, bool]:
        """Incrusta la textura. glTF solo sabe mezclar por alfa, así que lo que en el
        juego multiplica (rubor, sombras) o suma (luces) se convierte a su equivalente."""
        # Los normales son muchos y se ven pequeños: sus texturas van a la mitad y, sin transparencia, en JPEG.
        ligera = "normal" in self.t
        clave = id(tex), modo if modo in ("MULTIPLICA", "SUMA") or ligera and modo == "OPAQUE" else ""
        if clave not in self.texturas:
            img = imagen_de(tex)
            if ligera:
                if max(img.size) > 512:
                    img = img.resize([max(x * 512 // max(img.size), 1) for x in img.size], Image.LANCZOS)
                if modo == "OPAQUE":
                    img = img.convert("RGB")
            if clave[1] in ("MULTIPLICA", "SUMA"):
                px = np.asarray(img.convert("RGBA"), np.float32) / 255
                rgb, a = px[..., :3], px[..., 3:]
                if modo == "MULTIPLICA":
                    alfa = 1 - rgb.min(-1, keepdims=True)
                    rgb = (rgb - (1 - alfa)) / np.maximum(alfa, 1e-4)
                else:
                    alfa = rgb.max(-1, keepdims=True)
                    rgb, alfa = rgb / np.maximum(alfa, 1e-4), alfa * a
                px = np.clip(np.concatenate([rgb, alfa], -1) * 255 + 0.5, 0, 255).astype(np.uint8)
                img = Image.fromarray(px, "RGBA")
            con_alfa = img.mode == "RGBA" and img.getextrema()[3][0] < 250
            buf = io.BytesIO()
            jpeg = ligera and not con_alfa
            if jpeg:
                img.convert("RGB").save(buf, "JPEG", quality=92, subsampling=0)
            else:
                img.save(buf, "PNG", compress_level=4)
            i = self.g.anadir("images", {"name": tex.m_Name, "mimeType": "image/jpeg" if jpeg else "image/png",
                                         "bufferView": self.g.vista(buf.getvalue())})
            self.texturas[clave] = self.g.anadir("textures", {"source": i, "sampler": 0}), con_alfa
            self.vivas.append(tex)
        return self.texturas[clave]

    def textura_suelta(self, material: str):
        """Colas y uniformes genéricos no traen textura asignada: el juego la elige
        según el personaje. Se usa la variante cuyo nombre más se parece."""
        if self.t["tipo"] == "escenarios":
            return self.primera_textura(self.texturas_de_escenario(material))
        nombres = {a.nombre.rsplit("/", 1)[1]: a for a in self.t["sueltas"]}
        exactas = [nombres[x] for x in self.texturas_de_uniforme(material) if x in nombres]
        if exactas:
            return self.primera_textura(exactas)
        parte = re.search(r"_(cheek|eye|mayu|mouth|tear|face|hair)", material)
        parte = parte[1] if parte else ""
        cand = [a for a in self.t["sueltas"]
                if parte in a.nombre.rsplit("/", 1)[1]
                and (a.nombre.endswith("_diff") or (parte == "cheek" and re.search(r"cheek0$", a.nombre)))]
        if not parte:
            cand = [a for a in cand if not re.search(r"_(eye|mayu|mouth)", a.nombre)]
        if not cand:
            return None
        modelo = self.t["nombre"].rsplit("/", 1)[1].replace("pfb_", "").split("_")

        def parecido(a):
            tokens = a.nombre.rsplit("/", 1)[1].replace("tex_", "").split("_")
            return -len(os.path.commonprefix([tokens, modelo])), "/offline/" in a.nombre, a.nombre
        return self.primera_textura(sorted(cand, key=parecido)[:3])

    def texturas_de_uniforme(self, material: str) -> list[str]:
        """pfb_bdy<traje>_<altura>_<forma>_<busto> -> tex_bdy<traje>_<piel>_<busto>_diff,
        empezando por el tono de piel más claro. El 0001 (dorsal) reparte tres texturas."""
        m = re.search(r"/pfb_(bdy(\d{4}_\d\d)(?:_\d\d)?)_\d_\d_(\d)$", self.t["nombre"])
        if not m:
            return []
        traje, corto, busto = m[1], f"bdy{m[2]}", m[3]
        if corto.startswith("bdy0001"):
            if material.endswith("_0"):
                return [f"tex_{corto}_00_waku0_diff"]
            if material.endswith("_2"):
                return [f"tex_bdy0001_00_zekken0_{busto}_diff"]
        return [f"tex_{t}_{piel}_{busto}{fin}_diff" for piel in range(4)
                for t in (traje, f"{corto}_00") for fin in ("", "_00")]

    def texturas_de_escenario(self, material: str) -> list[Asset]:
        """mtl_env_X_002_turf00_lm00 -> tex_env_X_112_turf00. Los tres dígitos son
        estación, clima y hora; se prefiere primavera despejada a la hora del prefab."""
        m = re.match(r"mtl_(.+)_(\d{3})_([a-z]+\d*)", material)
        if not m:
            return []
        patron = re.compile(rf"tex_{re.escape(m[1])}_(\d{{3}})_{re.escape(m[3])}$")
        cand = [(c[1], a) for a in self.t["sueltas"] if (c := patron.match(a.nombre.rsplit("/", 1)[1]))]
        cand.sort(key=lambda x: (m[2][2] not in ("0", x[0][2]), x[0]))
        return [a for _, a in cand[:3]]

    def primera_textura(self, candidatas: list[Asset]):
        for a in candidatas:
            datos = leer_asset(self.persistent, a)
            if datos:
                # Un mod puede llevar varias en el mismo archivo: la que se llama como él.
                todas = [o.read() for o in UnityPy.load(datos).objects if o.type.name == "Texture2D"]
                suya = a.nombre.rsplit("/", 1)[-1]
                if todas:
                    return next((x for x in todas if x.m_Name.lower() == suya), todas[0])
        return None

    def material(self, renderer, pptr) -> int | None:
        origen = archivo_de(renderer)
        mat = self.p.seguir(origen, pptr)
        if mat is None:
            return None
        if id(mat) in self.materiales:
            return self.materiales[id(mat)]
        f = archivo_de(mat)
        nombre = mat.m_Name
        ranuras = dict(mat.m_SavedProperties.m_TexEnvs)
        principal = next((ranuras[k] for k in ("_MainTex", "_BaseMap") if k in ranuras
                          and ranuras[k].m_Texture.m_PathID), None)
        tex = self.p.seguir(f, principal.m_Texture) if principal else None
        fija = next((a for k, a in self.t.get("texturas", {}).items() if re.search(k, nombre)), None)
        if fija:
            tex = self.primera_textura([fija])
        if tex is None:
            tex = self.textura_suelta(nombre)
            principal = principal or ranuras.get("_MainTex")
        pbr = {"metallicFactor": 0.0, "roughnessFactor": 1.0}
        m = {"name": nombre, "pbrMetallicRoughness": pbr}
        if tex is None:
            self.avisos.append(f"{nombre}: sin textura")
            if "_tear" in nombre:  # lágrimas: ocultas salvo cuando el juego las anima
                pbr["baseColorFactor"], m["alphaMode"] = [1, 1, 1, 0], "BLEND"
            elif re.search("monitor|mirr?or", nombre):  # imagen generada en vivo por el juego
                pbr["baseColorFactor"] = [0.05, 0.05, 0.05, 1]
        elif type(tex).__name__ == "Texture2D":
            modo = self.transparencia(mat)
            i, alfa = self.textura(tex, modo)
            info = {"index": i}
            if principal:
                e, d = principal.m_Scale, principal.m_Offset
                if (e.x, e.y, d.x, d.y) != (1, 1, 0, 0):
                    # el origen de V está arriba en glTF y abajo en Unity
                    info["extensions"] = {"KHR_texture_transform": {
                        "offset": [d.x, 1 - e.y - d.y], "scale": [e.x, e.y]}}
                    self.g.j["extensionsUsed"] = ["KHR_texture_transform"]
            pbr["baseColorTexture"] = info
            if alfa and modo != "OPAQUE":
                m["alphaMode"] = "MASK" if modo == "MASK" else "BLEND"
        props = dict(mat.m_SavedProperties.m_Floats)
        if props.get("_Cull") == 0:
            m["doubleSided"] = True
        if self.t["mapas"]:
            self.guardar_mapas(f, ranuras)
        self.materiales[id(mat)] = self.g.anadir("materials", m)
        return self.materiales[id(mat)]

    def transparencia(self, mat) -> str:
        """OPAQUE, MASK, BLEND, MULTIPLICA o SUMA, según el shader del juego."""
        info = self.shaders.get(str(mat.m_Shader.m_PathID), {})
        if not info and (parte := re.search("_(cheek|mayu)", mat.m_Name.lower())):
            # Un mod con su propia copia del shader: se sabe por la pieza de la cara que es.
            return "MULTIPLICA" if parte[1] == "cheek" else "BLEND"
        floats = dict(mat.m_SavedProperties.m_Floats)
        cola = mat.m_CustomRenderQueue if mat.m_CustomRenderQueue > 0 else info.get("cola", 2000)
        # cada factor es un número fijo o el nombre de una propiedad del material
        ori, dst = (int(floats.get(x, d)) if isinstance(x, str) else x
                    for x, d in zip(info.get("mezcla", (1, 0)), (1, 0)))
        nombre = info.get("nombre", "").rsplit("Gallop/", 1)[-1]
        if (ori, dst) in ((2, 0), (0, 3), (2, 10)):
            return "MULTIPLICA"
        if dst == 1:
            return "SUMA"
        if dst != 0:
            return "MASK" if cola < 2500 else "BLEND"
        if cola >= 2500 and "Alpha" in nombre:
            return "BLEND"
        return "MASK" if 2445 <= cola < 2500 or re.search("cutoff|cutout", nombre, re.I) else "OPAQUE"

    def guardar_mapas(self, f, ranuras):
        for r in ranuras.values():
            tex = self.p.seguir(f, r.m_Texture)
            if tex is not None and type(tex).__name__ == "Texture2D":
                guardar_png(tex, self.t["destino"].parent / "mapas" / f"{tex.m_Name}.png")

    # --- todo junto ---
    def exportar(self) -> dict:
        total = self.anadir_prefab(self.p)
        if total["mallas"]:
            self.g.guardar(self.t["destino"])
        return total

    def anadir_prefab(self, paquete: Paquete, fusion: dict[str, int] | None = None) -> dict:
        self.p = paquete
        self.paquetes.append(paquete)
        self.crear_nodos(fusion or {})
        vertices = piezas = 0
        for o in list(self.p.principal.objects.values()):
            if o.type.name not in ("SkinnedMeshRenderer", "MeshRenderer"):
                continue
            r = o.read()
            nodo = self.por_objeto.get(r.m_GameObject.m_PathID)
            if o.type.name == "SkinnedMeshRenderer":
                ref, huesos = r.m_Mesh, r.m_Bones
            else:
                filtro = next((c for c in componentes(r.m_GameObject.read())
                               if c.type.name == "MeshFilter"), None)
                ref, huesos = (filtro.read().m_Mesh if filtro else None), []
            malla = self.p.seguir(self.p.principal, ref)
            if malla is not None and malla.m_Name.startswith("M_Tear") and "normal" in self.t:
                continue  # las lágrimas, que el juego lleva ocultas
            mats = [self.p.seguir(archivo_de(r), m) for m in r.m_Materials or []] if "normal" in self.t else []
            if mats and all(m is not None and "_tear" in m.m_Name.lower() for m in mats):
                continue  # las mismas, con otro nombre en un mod
            if malla is None or nodo is None:
                if ref and ref.m_PathID:
                    self.avisos.append(f"{self.g.j['nodes'][nodo]['name'] if nodo is not None else '?'}: "
                                       "no encuentro su malla")
                continue
            if id(malla) not in self.mallas:
                self.mallas[id(malla)] = self.leer_malla(malla)
            datos = self.mallas[id(malla)]
            if datos is None:
                continue
            attrs, submallas, h, n = datos
            extra, piel = self.crear_piel(malla, huesos, h, n) if huesos else (None, None)
            lote = getattr(r, "m_StaticBatchInfo", None)
            if lote is not None and lote.subMeshCount:
                submallas = submallas[lote.firstSubMesh:lote.firstSubMesh + lote.subMeshCount]
            prims = []
            for i, indices in enumerate(submallas):
                if indices is None:
                    continue
                prim = {"attributes": {**attrs, **(extra or {})}, "indices": indices}
                if r.m_Materials:
                    mat = self.material(r, r.m_Materials[min(i, len(r.m_Materials) - 1)])
                    if mat is not None:
                        prim["material"] = mat
                prims.append(prim)
            if not prims:
                continue
            m = self.g.anadir("meshes", {"name": malla.m_Name, "primitives": prims})
            if piel is None:
                self.g.j["nodes"][nodo]["mesh"] = m
            else:
                # una malla con piel ignora su nodo: va suelta en la raíz de la escena
                nuevo = self.g.anadir("nodes", {"name": f"{malla.m_Name}_malla", "mesh": m, "skin": piel})
                self.g.j["scenes"][0]["nodes"].append(nuevo)
            vertices += n
            piezas += 1
        return {"mallas": piezas, "vertices": vertices}


# =============================================================================
#  Chibis montados con los bailes de la caja de música
# =============================================================================
def leer_clip(clip) -> tuple[float, dict]:
    """AnimationClip -> (fps, {crc de la ruta del hueso: {propiedad glTF: array por fotograma}}).

    Unity reparte las curvas en tres bloques seguidos: "streamed" (tramos cúbicos),
    "dense" (un valor por fotograma) y "constant" (un solo valor)."""
    mc = clip.m_MuscleClip
    datos, fps = mc.m_Clip.data, clip.m_SampleRate
    n = max(1, round((mc.m_StopTime - mc.m_StartTime) * fps) + 1)
    t = mc.m_StartTime + np.arange(n) / fps
    st, de, co = datos.m_StreamedClip, datos.m_DenseClip, datos.m_ConstantClip
    fijos = np.asarray(co.data if co else [], np.float32)
    valores = np.zeros((n, st.curveCount + de.m_CurveCount + len(fijos)), np.float64)

    enteros = np.asarray(st.data, np.uint32)
    reales = enteros.view(np.float32)
    i = 0
    while i + 1 < len(enteros):
        inicio, claves = float(reales[i]), int(enteros[i + 1])
        i += 2
        desde = int(np.searchsorted(t, inicio - 1e-4)) if np.isfinite(inicio) or inicio < 0 else n
        dt = np.clip(t[desde:] - inicio, 0, None) if abs(inicio) < 1e30 else np.zeros(n - desde)
        for _ in range(claves):
            a, b, c, d = reales[i + 1:i + 5].astype(np.float64)
            valores[desde:, enteros[i]] = ((a * dt + b) * dt + c) * dt + d  # lo pisa la clave siguiente
            i += 5
    if de.m_CurveCount:
        muestras = np.asarray(de.m_SampleArray, np.float32).reshape(-1, de.m_CurveCount)
        k = np.clip(np.rint((t - de.m_BeginTime) * de.m_SampleRate).astype(int), 0, len(muestras) - 1)
        valores[:, st.curveCount:st.curveCount + de.m_CurveCount] = muestras[k]
    valores[:, st.curveCount + de.m_CurveCount:] = fijos

    pistas, col = collections.defaultdict(dict), 0
    for b in clip.m_ClipBindingConstant.genericBindings:
        if b.typeID != 4 or b.attribute not in (1, 2, 3):
            raise ValueError(f"{clip.m_Name}: curva no admitida (tipo {b.typeID}, atributo {b.attribute})")
        ancho = 4 if b.attribute == 2 else 3
        v = valores[:, col:col + ancho].copy()
        col += ancho
        if b.attribute == 1:
            pistas[b.path]["translation"] = v * [-1, 1, 1]
        elif b.attribute == 3:
            pistas[b.path]["scale"] = v
        else:
            v = v / np.maximum(np.linalg.norm(v, axis=1, keepdims=True), 1e-9) * [1, -1, -1, 1]
            for f in range(1, n):  # q y -q son el mismo giro: se elige el camino corto
                if v[f] @ v[f - 1] < 0:
                    v[f] = -v[f]
            pistas[b.path]["rotation"] = v
    if col != valores.shape[1]:
        raise ValueError(f"{clip.m_Name}: {valores.shape[1]} curvas, pero los huesos usan {col}")
    return fps, dict(pistas)


class ExportadorChibi(Exportador):
    REPOSO = {"translation": [0, 0, 0], "rotation": [0, 0, 0, 1], "scale": [1, 1, 1]}
    # pieza de la cara -> (dato del baile, filas de su textura); todas tienen 4 columnas
    CARA = {"M_Eye": ("ojos", 8), "M_Mouth": ("boca", 8), "M_Mayu_L": ("ceja_l", 4), "M_Mayu_R": ("ceja_r", 4)}

    def exportar(self) -> dict:
        total = self.anadir_prefab(self.p)
        cuerpo = dict(self.rutas)
        huesos = {r.rsplit("/", 1)[-1]: n for r, n in cuerpo.items()}
        faltan = []
        for pieza in self.t["piezas"]:
            p = Paquete(self.persistent, pieza)
            faltan += p.faltan
            if p.principal is None:
                raise ValueError(f"falta la pieza {pieza[0].nombre}")
            suma = self.anadir_prefab(p, huesos)
            total = {k: total[k] + suma[k] for k in total}
        self.avisos += [f"dependencia no descargada: {x}" for x in faltan]
        caras = self.crear_expresiones()
        self.crear_bailes({zlib.crc32(r.encode()): n for r, n in cuerpo.items()}, caras)
        self.g.guardar(self.t["destino"])
        return total

    def crear_expresiones(self) -> dict:
        """El juego cambia de gesto desplazando la textura, algo que glTF no puede animar.
        Se crea una copia de cada ojo/boca/ceja por gesto y se enseña solo la que toca."""
        nodos, salida = self.g.j["nodes"], {}
        for i in range(len(nodos)):
            nombre = nodos[i]["name"]
            if nombre not in self.CARA or "mesh" not in nodos[i]:
                continue
            dato, filas = self.CARA[nombre]
            base = self.g.j["meshes"][nodos[i]["mesh"]]
            padre = next(x for x in nodos if i in x.get("children", ()))
            salida[dato] = {}
            for v in sorted({b[dato] for b in self.t["bailes"]} | {self.t["gesto"][dato]}):
                prims = []
                for pr in base["primitives"]:
                    uv = self.leer_accesor(pr["attributes"]["TEXCOORD_0"]) + np.float32([v % 4 / 4, v // 4 / filas])
                    prims.append({**pr, "attributes": {**pr["attributes"],
                                                       "TEXCOORD_0": self.g.accesor(uv, "VEC2", 34962)}})
                nodo = {**nodos[i], "name": f"{nombre}_{v:02}",
                        "mesh": self.g.anadir("meshes", {"name": f"{nombre}_{v:02}", "primitives": prims})}
                escala = nodo.get("scale", [1, 1, 1])
                if v != self.t["gesto"][dato]:
                    nodo["scale"] = [0, 0, 0]
                salida[dato][v] = self.g.anadir("nodes", nodo), escala
                padre["children"].append(salida[dato][v][0])
            del nodos[i]["mesh"]
        return salida

    def leer_accesor(self, i: int) -> np.ndarray:
        a = self.g.j["accessors"][i]
        ini = self.g.j["bufferViews"][a["bufferView"]]["byteOffset"]
        return np.frombuffer(bytes(self.g.bin[ini:ini + a["count"] * 8]), np.float32).reshape(-1, 2)

    def crear_bailes(self, por_crc: dict, caras: dict):
        g, tiempos = self.g, {}

        def tiempo(n, fps):
            if (n, fps) not in tiempos:
                t = (np.arange(n) / fps).astype(np.float32)
                tiempos[n, fps] = i = g.accesor(t, "SCALAR")
                g.j["accessors"][i].update(min=[float(t[0])], max=[float(t[-1])])
            return tiempos[n, fps]

        if self.t.get("sin_clips"):
            return
        clips = [(b, parte, *clip_en_cache(self.persistent, a))
                 for b in self.t["bailes"] for parte, a in b["clips"].items()]
        # una pista que nunca se aparta de la postura de reposo en ningún baile sobra
        utiles = set()
        for _, _, _, pistas in clips:
            for hueso, props in pistas.items():
                for prop, v in props.items():
                    if hueso in por_crc:
                        reposo = g.j["nodes"][por_crc[hueso]].get(prop, self.REPOSO[prop])
                        dif = np.abs(v - reposo).max()
                        if prop == "rotation":
                            dif = min(dif, np.abs(v + reposo).max())
                        if dif > 1e-4:
                            utiles.add((hueso, prop))
                    else:
                        utiles.add((hueso, prop))
        sin_hueso = set()
        for baile, parte, fps, pistas in clips:
            canales, muestreos = [], []

            def canal(nodo, prop, valores, modo):
                valores = np.ascontiguousarray(valores, np.float32)
                if len(valores) > 1 and np.abs(valores - valores[0]).max() < 1e-6:
                    valores = valores[:1]
                muestreos.append({"input": tiempo(len(valores), fps), "interpolation": modo,
                                  "output": g.accesor(valores, "VEC4" if prop == "rotation" else "VEC3")})
                canales.append({"sampler": len(muestreos) - 1, "target": {"node": nodo, "path": prop}})

            for hueso, props in pistas.items():
                for prop, v in props.items():
                    if hueso not in por_crc:
                        sin_hueso.add(hueso)
                    elif (hueso, prop) in utiles:
                        canal(por_crc[hueso], prop, v, "LINEAR")
            for dato, copias in caras.items():
                if len(copias) > 1:
                    for v, (nodo, escala) in copias.items():
                        canal(nodo, "scale", np.array([escala if v == baile[dato] else [0, 0, 0]]), "STEP")
            g.j.setdefault("animations", []).append(
                {"name": f"{baile['nombre']}_{parte}", "channels": canales, "samplers": muestreos})
        if sin_hueso:
            self.avisos.append(f"los bailes mueven {len(sin_hueso)} huesos que este chibi no tiene")


class ExportadorNormal(Exportador):
    """Un personaje a tamaño normal: cuerpo, cabeza y cola en un solo esqueleto. Sin movimientos: sus
    huesos se llaman como los de los chibis y tienen los mismos giros, y la app usa los bailes de ellos."""

    def exportar(self) -> dict:
        total = self.anadir_prefab(self.p)
        huesos = {r.rsplit("/", 1)[-1]: n for r, n in self.rutas.items()}
        for pieza in self.t["piezas"]:
            p = Paquete(self.persistent, pieza)
            if p.principal is None:
                raise ValueError(f"falta la pieza {pieza[0].nombre}")
            suma = self.anadir_prefab(p, huesos)
            total = {k: total[k] + suma[k] for k in total}
        for n in self.g.j["scenes"][0]["nodes"]:
            nodo = self.g.j["nodes"][n]
            nodo["scale"] = [x * self.t["estatura"] for x in nodo.get("scale", [1, 1, 1])]
        self.g.j["extras"] = {"tela": [t for a in self.t["telas"] if (t := self.leer_tela(a))]}
        self.g.guardar(self.t["destino"])
        return total

    def leer_tela(self, a: Asset) -> dict | None:
        """Los muelles de la falda, el pelo y la cola, y las partes del cuerpo con las que chocan."""
        p = Paquete(self.persistent, [a])
        t = next((x for o in (p.principal.objects.values() if p.principal else ()) if o.type.name == "MonoBehaviour"
                  and "springParam" in (x := o.read_typetree())), None)
        if t is None:
            self.avisos.append(f"{a.nombre}: sin datos de tela")
            return None

        def punto(v):  # como el resto del modelo, con la X al revés
            return [-v["x"], v["y"], v["z"]]

        choques = [{"nombre": c["_collisionName"], "hueso": c["_targetObjectName"], "a": punto(c["_offset"]),
                    "b": punto(c["_offset2"] if c["_type"] == 2 else c["_offset"]), "radio": c["_radius"],
                    "dentro": bool(c["_isInner"])} for c in t["collisionParam"] if not c["_isOtherTarget"]]
        cadenas = [[{"hueso": h["_boneName"], "rigidez": h["_stiffnessForce"], "freno": h["_dragForce"],
                     "peso": h["_gravity"], "radio": h["_collisionRadius"], "choques": h["_collisionNameList"],
                     "giro": max(h["_limitAngleMin"].values()) if h["_isLimit"] else 80}
                    for h in (raiz, *raiz["_childElements"])] for raiz in t["springParam"]]
        return {"choques": choques, "cadenas": cadenas}


def clip_en_cache(persistent: str, a: Asset) -> tuple[float, dict]:
    clips = _ctx.setdefault("clips", {})
    if a.nombre not in clips:
        datos = leer_asset(persistent, a)
        if datos is None:
            raise FileNotFoundError(f"baile no descargado: {a.nombre}")
        clip = next(o.read() for o in UnityPy.load(datos).objects if o.type.name == "AnimationClip")
        clips[a.nombre] = leer_clip(clip)
    return clips[a.nombre]


def componentes(go):
    for c in go.m_Component:
        c = getattr(c, "component", None) or (c[1] if isinstance(c, tuple) else c)
        try:
            yield c.deref()
        except (FileNotFoundError, KeyError, ValueError):
            continue


def guardar_png(tex, ruta: Path):
    if ruta.exists():
        return
    try:
        with escritura_segura(ruta) as f:
            tex.image.save(f, "PNG", compress_level=4)
    except PermissionError:
        if not ruta.exists():  # si existe, otro proceso acaba de guardar la misma textura
            raise


# =============================================================================
#  Procesos de trabajo
# =============================================================================
_ctx: dict = {}


def iniciar_proceso(persistent, shaders):
    _ctx.update(persistent=persistent, shaders=shaders)


def procesar(tarea: dict) -> dict:
    res = {"nombre": tarea["nombre"], "destino": str(tarea["destino"]), "estado": "ok",
           "mallas": 0, "vertices": 0, "avisos": []}
    try:
        paquete = Paquete(_ctx["persistent"], tarea["assets"])
        if tarea["nombre"].split("#")[0] in paquete.faltan:
            return {**res, "estado": "no descargado"}
        ex = (ExportadorNormal if "normal" in tarea else ExportadorChibi if "piezas" in tarea else Exportador)(paquete, tarea, _ctx["shaders"], _ctx["persistent"])
        res.update(ex.exportar())
        res["avisos"] = ex.avisos + [f"dependencia no descargada: {x}" for x in paquete.faltan]
        if not res["mallas"]:
            res["estado"] = "sin malla"
        elif tarea["variantes"]:
            for a in tarea["variantes"]:
                ruta = tarea["destino"].parent / "variantes" / f"{a.nombre.rsplit('/', 1)[1]}.png"
                datos = None if ruta.exists() else leer_asset(_ctx["persistent"], a)
                for o in UnityPy.load(datos).objects if datos else ():
                    if o.type.name == "Texture2D":
                        guardar_png(o.read(), ruta)
    except Exception as e:  # un modelo roto no debe parar el resto; queda en el informe
        res.update(estado="error", avisos=[f"{type(e).__name__}: {e}"])
    return res


def leer_shaders(persistent: str, asset: Asset | None) -> dict:
    """path_id -> nombre, cola de dibujado y modo de mezcla, para saber qué es transparente."""
    datos = leer_asset(persistent, asset) if asset else None
    colas = {"background": 1000, "geometry": 2000, "alphatest": 2450, "transparent": 3000, "overlay": 4000}
    salida = {}
    for o in UnityPy.load(datos).objects if datos else ():
        if o.type.name != "Shader":
            continue
        try:
            forma = o.read().m_ParsedForm
            info = {"nombre": forma.m_Name}
            if forma.m_SubShaders:
                sub = forma.m_SubShaders[0]
                tags = {k.lower(): v for k, v in sub.m_Tags.tags}
                m = re.match(r"([a-z]+)([+-]\d+)?$", tags.get("queue", "Geometry").lower().replace(" ", ""))
                if m:
                    info["cola"] = colas.get(m[1], 2000) + int(m[2] or 0)
                if sub.m_Passes:
                    b = sub.m_Passes[0].m_State.rtBlend0
                    info["mezcla"] = [int(x.val) if x.name in ("", "<noninit>") else x.name
                                      for x in (b.srcBlend, b.destBlend)]
            salida[str(o.path_id)] = info
        except Exception:
            continue  # sin datos de este shader se usa solo el nombre del material
    return salida


# =============================================================================
#  Programa principal
# =============================================================================
def abrir_master(persistent: Path):
    mdb = (persistent / "master" / "master.mdb").as_posix()
    con = sqlite3.connect("file:" + urllib.parse.quote(mdb) + "?mode=ro&immutable=1", uri=True)
    con.row_factory = sqlite3.Row
    return con


def leer_bailes(con, assets: dict) -> list[dict]:
    """Los bailes de la caja de música, con sus animaciones y su gesto."""
    bailes = []
    for r in con.execute(
            "select s.label, s.body_motion, group_concat(distinct j.song_type) tipos, f.eyebrow_l, f.eyebrow_r, "
            "f.eye_l, f.mouth from jukebox_motion_data j join mini_motion_set s on s.id=j.motion_id "
            "join mini_face_type_data f on f.label=s.chara_face_type group by s.id order by s.id"):
        ruta = f"3d/motion/mini/event/body/type00/anm_min_eve_type00_{r['body_motion']}"
        clips = {p: assets[f"{ruta}_{s}"] for p, s in (("entrada", "s"), ("bucle", "loop"), ("salida", "e"))
                 if f"{ruta}_{s}" in assets}
        if clips:
            bailes.append({"nombre": f"{r['label']}_{r['body_motion']}", "clips": clips,
                           "tipos": [int(x) for x in r["tipos"].split(",")], "ojos": r["eye_l"],
                           "boca": r["mouth"], "ceja_l": r["eyebrow_l"], "ceja_r": r["eyebrow_r"]})
    return bailes


def otros_movimientos(con, assets: dict, ident: str = "") -> list[dict]:
    """Lo que hacen en la caja sin bailar: estar quietas y el gesto con el que agradecen un Umazing!"""
    ruta = "3d/motion/mini/event/body/"
    quieta = assets.get(f"{ruta}chara/chr{ident}_00/anm_min_eve_chr{ident}_00_idle01_loop",
                        assets.get(f"{ruta}type00/anm_min_eve_type00_idle01_loop"))
    r = [{"nombre": "quieta", "clips": {"bucle": quieta}, "ojos": 0, "boca": 1, "ceja_l": 0, "ceja_r": 0}] if quieta else []
    for m in con.execute("select s.body_motion, f.eyebrow_l, f.eyebrow_r, f.eye_l, f.mouth from mini_motion_set s "
                         "join mini_face_type_data f on f.label=s.chara_face_type where s.label='Jukebox17'"):
        gesto = assets.get(f"{ruta}type00/anm_min_eve_type00_{m['body_motion'].lower()}")
        if gesto:
            r.append({"nombre": "umazing", "clips": {"gesto": gesto}, "ojos": m["eye_l"], "boca": m["mouth"],
                      "ceja_l": m["eyebrow_l"], "ceja_r": m["eyebrow_r"]})
    return r


def guardar_canciones(con, bailes: list[dict], ruta: Path):
    """Qué bailes puede elegir el juego con cada canción."""
    with escritura_segura(ruta) as f:
        texto = io.TextIOWrapper(f, "utf-8-sig", newline="")
        w = csv.writer(texto, delimiter=";")
        w.writerow(["id", "cancion", "tipo", "bailes"])
        for r in con.execute("select m.music_id, m.song_type, t.text from jukebox_music_data m left join text_data t "
                             'on t.category=16 and t."index"=m.music_id order by m.music_id'):
            nombre = (r["text"] or "").replace("\\n", " ")
            w.writerow([r["music_id"], nombre, r["song_type"],
                        ", ".join(b["nombre"] for b in bailes if r["song_type"] in b["tipos"])])
        texto.flush()
        texto.detach()


def tareas_de_bailes(filtros, assets, deps, nombres, con, bailes, salida: Path, uniforme=False,
                     de_la_app=False) -> list[dict]:
    """Un chibi por personaje y traje propio o, con `uniforme`, uno por personaje con el
    uniforme escolar, que es como salen en la caja de música del juego. Los trajes `de_la_app`
    van sin los movimientos, que son la mitad de lo que ocupan: la app usa los del uniforme."""
    chibi, tareas = "3d/chara/mini/", []
    personajes = {r["id"]: r for r in con.execute("select id, skin, tail_model_id from chara_data")}
    colas = {(r["chara_id"], r["body_type_sub"]): r["tail_model_id"] for r in con.execute(
        "select chara_id, body_type_sub, tail_model_id from dress_data where chara_id>0 and tail_model_id>0")}
    texturas = [n for n in sorted(assets) if n.startswith(chibi) and "/textures/" in n]

    def buscar(patron):
        return next((assets[n] for n in texturas if re.search(patron, n)), None)

    if uniforme:
        cuerpo = f"{chibi}body/mbdy0002_00/pfb_mbdy0002_00_00_0"
        lista = [(cuerpo, m[1], "00") for x in sorted(assets) if cuerpo in assets
                 and (m := re.match(chibi + r"head/mchr(\d{4})_00/pfb_mchr\1_00_hair$", x))]
    else:
        lista = [(x, m[1], m[2]) for x in sorted(assets)
                 if (m := re.match(chibi + r"body/mbdy([1-9]\d{3})_(\d\d)/pfb_mbdy\1_\2$", x))]
    for n, ident, traje in lista:
        if int(ident) not in personajes:
            continue
        quien = nombres.get(ident, "")
        if filtros and not any(f in n.lower() or f in quien.lower() or f in ident for f in filtros):
            continue
        pelo = next((x for t in (traje, "00") if (x := f"{chibi}head/mchr{ident}_{t}/pfb_mchr{ident}_{t}_hair")
                     in assets), None)
        cara = f"{chibi}head/mchr0001_00/pfb_mchr0001_00_face0"
        if not pelo or cara not in assets:
            continue
        piel = personajes[int(ident)]["skin"]
        cola = colas.get((int(ident), int(traje)), personajes[int(ident)]["tail_model_id"])
        prefab_cola = f"{chibi}tail/mtail{cola:04}_00/pfb_mtail{cola:04}_00"
        piezas = [pelo, cara] + ([prefab_cola] if cola > 0 and prefab_cola in assets else [])
        fijas = {"_face0$": buscar(rf"tex_mchr0001_00_face0_{piel}_diff$"),
                 "_cheek$": buscar(rf"tex_mchr0001_00_face0_{piel}_cheek1$"),
                 r"mtail\d+": buscar(rf"tex_mtail{max(cola, 0):04}_\d\d_{ident}_diff$")}
        for material, textura in (("eye", "eye"), ("mouth", "mouth"), ("mayu", "mayu")):
            fijas[f"mchr0001_00_{material}"] = (buscar(rf"tex_mchr{ident}_{traje}_{textura}_diff$")
                                                or buscar(rf"tex_mchr{ident}_00_{textura}_diff$"))
        if uniforme:
            fijas[r"mbdy0002"] = buscar(rf"tex_mbdy0002_00_00_{piel}_0_diff$")
            propios = bailes + otros_movimientos(con, assets, ident)
            destino = salida / "jukebox" / "chibis" / f"{ident}.glb"
        else:
            propios = bailes + (otros_movimientos(con, assets, ident) if de_la_app else [])  # por sus caras
            carpeta = f"{ident} ({quien})" if quien else ident
            destino = salida / "bailes" / carpeta / f"chibi{ident}_{traje}.glb"
            if de_la_app:
                destino = salida / "jukebox" / "trajes" / f"{ident}_{traje}.glb"
        app = uniforme or de_la_app
        tareas.append({"nombre": f"{n}#{ident}" if app else n, "tipo": "jukebox" if app else "bailes", "personaje": quien, "sin_clips": de_la_app, "assets": con_dependencias(n, assets, deps),
                       "piezas": [con_dependencias(x, assets, deps) for x in piezas],
                       "texturas": {k: v for k, v in fijas.items() if v}, "bailes": propios,
                       "gesto": {"ojos": 0, "boca": 1, "ceja_l": 0, "ceja_r": 0},  # WaraiA, la sonrisa normal
                       "sueltas": [], "variantes": [], "mapas": False,
                       "destino": destino})
    return tareas


def tareas_de_personajes(filtros, assets, deps, nombres, con, bailes, salida: Path) -> list[dict]:
    """Todo lo que baila en la app: chibis con el uniforme, sus trajes y los de tamaño normal."""
    comunes = filtros, assets, deps, nombres, con, bailes, salida
    return (tareas_de_bailes(*comunes, uniforme=True) + tareas_de_bailes(*comunes, de_la_app=True)
            + tareas_de_normales(*comunes[:5], salida))


def tareas_de_normales(filtros, assets, deps, nombres, con, salida: Path, mas: tuple = ()) -> list[dict]:
    """Los de los chibis a tamaño normal, con el uniforme y sus trajes, y los personajes no jugables,
    que solo existen así."""
    tareas, texturas = [], collections.defaultdict(list)
    for n in sorted(assets):
        if n.startswith("3d/chara/") and "/textures/" in n and re.search("(_diff|_cheek0)$", n):
            texturas[n.split("/textures/")[0]].append(assets[n])
    colas = {(r["chara_id"], r["body_type_sub"]): r["tail_model_id"] for r in con.execute(
        "select chara_id, body_type_sub, tail_model_id from dress_data where chara_id>0 and tail_model_id>0")}
    trajes = collections.defaultdict(list)
    for n in sorted(assets):
        if m := re.match(r"3d/chara/mini/body/mbdy([1-9]\d{3})_(\d\d)/pfb_mbdy\1_\2$", n):
            trajes[int(m[1])].append(m[2])
    for i, t in mas:  # los que ese personaje no se pone en la caja, para los mods
        if t not in trajes[i]:
            trajes[i].append(t)
    for r in con.execute("select id, height, shape, bust, skin, scale, tail_model_id from chara_data order by id"):
        i, quien = r["id"], nombres.get(str(r["id"]), "")
        uniforme = next((x for k in ("00", "03") if (x := f"3d/chara/body/bdy0002_00/pfb_bdy0002_00_{k}_{r['height']}_{r['shape']}_{r['bust']}")
                         in assets), None)
        con_chibi = f"3d/chara/mini/head/mchr{i}_00/pfb_mchr{i}_00_hair" in assets
        lista = [(uniforme, "00", "")] if con_chibi else [(f"3d/chara/body/bdy{i}_00/pfb_bdy{i}_00", "00", "")]
        lista += [(f"3d/chara/body/bdy{i}_{t}/pfb_bdy{i}_{t}", t, f"_{t}") for t in (trajes[i] if con_chibi else ())]
        for cuerpo, traje, sufijo in lista:
            cabeza = next((x for t in (traje, "00") if (x := f"3d/chara/head/chr{i}_{t}/pfb_chr{i}_{t}") in assets), None)
            if cuerpo not in assets or not cabeza or filtros and not any(f in f"normal{i}{sufijo}" or f in quien.lower() for f in filtros):
                continue
            cola = colas.get((i, int(traje)), r["tail_model_id"]) if sufijo else r["tail_model_id"]
            cola = f"3d/chara/tail/tail{max(cola, 0):04}_00/pfb_tail{max(cola, 0):04}_00"
            piezas = [cabeza] + ([cola] if cola in assets else [])
            carpetas = [x.rsplit("/", 1)[0] for x in (cuerpo, *piezas)]
            telas = [f"{c}/clothes/pfb_{c.rsplit('/', 1)[-1]}_cloth00" for c in carpetas]
            if cuerpo == uniforme and "/pfb_bdy0002_00_03" in cuerpo:
                telas[0] = telas[0].replace("_cloth00", "_03_cloth00")
            fijas = {r"_tail\d+": next((a for a in texturas[carpetas[-1]] if a.nombre.endswith(f"_{i}_diff")), None)}
            if cuerpo == uniforme:
                fijas["bdy0002"] = assets.get(f"3d/chara/body/bdy0002_00/textures/tex_{'_'.join(uniforme.split('_')[2:5])}"
                                              f"_{r['skin']}_{r['bust']}_diff")
            tareas.append({"nombre": f"{cuerpo}#normal{i}{sufijo}", "tipo": "jukebox", "personaje": quien, "normal": True,
                           "assets": con_dependencias(cuerpo, assets, deps),
                           "piezas": [con_dependencias(x, assets, deps) for x in piezas],
                           "texturas": {k: v for k, v in fijas.items() if v}, "estatura": r["scale"] / 160,
                           "sueltas": [a for c in carpetas for a in texturas[c]], "variantes": [], "mapas": False,
                           "telas": [assets[x] for x in telas if x in assets],
                           "destino": salida / "jukebox" / "normales" / f"{i}{sufijo}.glb"})
    return tareas


CAJA = {"caja": "sourceresources/3d/env/home/home10001/addition/prefabs/pfb_env_home10001_addprop002_000",
        "mini": "3d/env/home/jukebox/mini/pfb_mini_jukebox"}


def tareas_de_la_caja(assets, deps, salida: Path) -> list[dict]:
    return [{"nombre": n, "tipo": "jukebox", "personaje": "", "assets": con_dependencias(n, assets, deps),
             "sueltas": [], "variantes": [], "mapas": True, "destino": salida / "jukebox" / f"{k}.glb"}
            for k, n in CAJA.items() if n in assets]


def sin_etiquetas(texto: str) -> str:
    """Fuera <i>, <color=...> y compañía, que solo entiende el juego."""
    return re.sub(r"</?[a-z]+(=[^<>]*)?>", "", texto)


def leer_textos(con, categoria: int) -> dict[int, str]:
    return {i: sin_etiquetas(t).replace("\\n", "\n").strip()
            for i, t in con.execute('select "index", text from text_data where category=?', (categoria,))}


def textos_de_los_dos() -> dict[str, dict[int, dict[int, str]]]:
    """Textos de cada juego instalado: el global los tiene en inglés y el de Japón, en japonés."""
    textos = {}
    for persistent in buscar_juegos():
        try:
            region, indice = abrir_indice(persistent)
            indice.close()
            if region not in textos:
                con = abrir_master(persistent)
                textos[region] = {c: leer_textos(con, c) for c in (6, 14, 16, 17, 128, 228, 372)}
                con.close()
        except (SystemExit, sqlite3.Error):
            pass  # el otro juego es una ayuda, no hace falta
    return textos


def creditos_en_ingles(texto: str) -> str:
    """Los de canciones que aún no han salido en Global: se traduce el papel de cada persona."""
    for ja, en in (("ストリングスアレンジ", "Strings"), ("作詞", "Lyrics"), ("作曲", "Music"), ("編曲", "Arrangement")):
        texto = texto.replace(ja, en)
    texto = re.sub(r"(?<=Lyrics|.Music)・(?=Music|Arrangement)", " / ", texto)
    return re.sub(r"\s*[：:]\s*", ": ", texto).replace("、", ", ").replace("・", ", ").replace("　", " ")


def guardar_datos_jukebox(con, bailes, nombres, persistent: Path, assets, carpeta: Path, tareas: list[dict]):
    """datos.json (personajes, comentarios, canciones y bailes), las carátulas y los colores de las luces.
    `tareas` son los modelos que se podrían sacar: cuentan los que el juego ya haya descargado."""
    hay = {f"{t['destino'].parent.name}/{t['destino'].stem}" for t in tareas if t["assets"][0].hash and
           (persistent / "dat" / t["assets"][0].hash[:2] / t["assets"][0].hash).exists()}
    audios = buscar_audios([persistent, *buscar_juegos()])[0]
    con_letra = {int(m[1]) for m in re.finditer(r"/m(\d+)_lyrics", " ".join(buscar_letras([persistent, *buscar_juegos()])))}
    # Primero los textos oficiales; para lo que aún no ha salido en Global, traducciones_en.json.
    textos = textos_de_los_dos()
    ingles, japones = textos.get("global", {}), textos.get("jp", {})
    propias, de_japon = (json.loads(p.read_text("utf-8")) if (p := Path(__file__).with_name(n)).exists() else {}
                         for n in ("traducciones_en.json", "nombres_jp.json"))

    def en(categoria, i, mias="", si_no=None):
        return ingles.get(categoria, {}).get(i) or propias.get(mias, {}).get(str(i)) or si_no

    def jp(categoria, i, mias="", si_no=""):
        """En japonés, del juego de Japón; sin él, al menos los nombres."""
        return japones.get(categoria, {}).get(i) or de_japon.get(mias, {}).get(str(i)) or si_no

    trajes, nombres_de_traje = collections.defaultdict(list), leer_textos(con, 14)
    for r in con.execute("select id, chara_id, body_type_sub from dress_data where chara_id>0 order by body_type_sub, id"):
        traje = f"{r['body_type_sub']:02}"
        if f"trajes/{r['chara_id']}_{traje}" in hay and all(t["id"] != traje for t in trajes[r["chara_id"]]):
            nombre = nombres_de_traje.get(r["id"], traje)
            trajes[r["chara_id"]].append({"id": traje, "nombre_en": en(14, r["id"], "trajes", nombre).replace("\n", " "),
                                          "nombre_jp": jp(14, r["id"], si_no=nombre).replace("\n", " ")})

    comentarios = collections.defaultdict(list)
    for r in con.execute('select distinct j.id, j.chara_id, t.text from jukebox_comment j join text_data t '
                         'on t.category=228 and t."index"=j.id order by j.id'):
        texto = sin_etiquetas(r["text"]).replace("\\n", "\n")
        comentarios[r["chara_id"]].append((texto.replace("\n", " "),
                                           en(228, r["id"], "comentarios", texto).replace("\n", " "),
                                           jp(228, r["id"], si_no=texto).replace("\n", " ")))
    con_chibi = {int(m[1]) for x in assets if (m := re.match(r"3d/chara/mini/head/mchr(\d{4})_00/pfb_mchr\1_00_hair$", x))
                 and f"chibis/{m[1]}" in hay}
    personajes = [{"id": r["id"], "nombre": nombres.get(str(r["id"]), str(r["id"])),
                   "nombre_en": en(6, r["id"], "personajes") or japones.get(372, {}).get(r["id"]) or nombres.get(str(r["id"]), ""),
                   "color": r["ui_color_main"], "sin_chibi": r["id"] not in con_chibi,
                   "nombre_jp": jp(6, r["id"], "personajes", nombres.get(str(r["id"]), "")),
                   "trajes": trajes[r["id"]],
                   **{campo: [c[i] for c in dict.fromkeys(comentarios[r["id"]])]
                      for i, campo in enumerate(("comentarios", "comentarios_en", "comentarios_jp"))}}
                  for r in con.execute("select id, ui_color_main from chara_data order by id")
                  if r["id"] in con_chibi or f"normales/{r['id']}" in hay]

    titulos, creditos, descripciones = (leer_textos(con, c) for c in (16, 17, 128))
    canciones = []
    for i, in con.execute("select music_id from jukebox_music_data where is_hidden=0 order by sort").fetchall():
        asset = assets.get(f"3d/env/home/jukebox/jacket/home_jacket_icon_l_{i}")
        if i not in titulos or not asset:
            continue
        for o in UnityPy.load(leer_asset(str(persistent), asset) or b"").objects:
            if o.type.name == "Texture2D":
                guardar_png(o.read(), carpeta / "canciones" / f"{i}.png")
        titulo = titulos[i].replace("\n", " ")
        canciones.append({"id": i, "archivo": str(audios[i][1]) if i in audios else "", "letra": i in con_letra, "titulo": titulo, "titulo_en": en(16, i, si_no=titulo).replace("\n", " "),
                          "titulo_jp": jp(16, i, "canciones", titulo).replace("\n", " "),
                          "creditos": creditos.get(i, ""),
                          "creditos_en": en(17, i) or creditos_en_ingles(creditos.get(i, "")),
                          "creditos_jp": jp(17, i, si_no=creditos.get(i, "")),
                          "descripcion_jp": jp(128, i, si_no=descripciones.get(i, "")).replace("\n", " "),
                          "descripcion": descripciones.get(i, "").replace("\n", " "),
                          "descripcion_en": en(128, i, "canciones", descripciones.get(i, "")).replace("\n", " ")})
    with escritura_segura(carpeta / "datos.json") as f:
        f.write(json.dumps({"juego": str(persistent), "personajes": personajes,
                            "bailes": [{"nombre": b["nombre"], "tipos": b["tipos"]} for b in bailes],
                            "canciones": canciones},
                           ensure_ascii=False, indent=1).encode())
    for n in (x for x in assets if re.search(r"/jukebox/lamp/home_musiclamp_\d{4}$", x)):
        for o in UnityPy.load(leer_asset(str(persistent), assets[n]) or b"").objects:
            if o.type.name == "Texture2D":
                guardar_png(o.read(), carpeta / "luces" / f"{n[-1]}.png")


def leer_awb(datos: bytes) -> tuple[int, bytes]:
    """La subclave y la primera pista de un .awb (contenedor AFS2 de CRI)."""
    if datos[:4] != b"AFS2":
        raise ValueError("no es un .awb")
    ancho, (ancho_id, n, alineado, subclave) = datos[5], struct.unpack_from("<HIHH", datos, 6)
    i = 16 + ancho_id * n
    inicio, fin = (int.from_bytes(datos[i + k * ancho:i + (k + 1) * ancho], "little") for k in (0, 1))
    return subclave, datos[-(-inicio // alineado) * alineado:fin]


def convertir_cancion(ffmpeg: str, awb: Path, destino: Path):
    """De HCA a Ogg Vorbis, al volumen habitual de los servicios de música: en el juego van muy bajas."""
    subclave, datos = leer_awb(awb.read_bytes())
    hz, muestras = decodificar_hca(datos, CLAVE_AUDIO, subclave)
    crudo = muestras.tobytes()

    def lanzar(*mas):
        p = subprocess.run([ffmpeg, "-hide_banner", "-nostats", "-y", "-f", "f32le", "-ar", str(hz), "-ac", "2", "-i", "-", *mas],
                           capture_output=True, input=crudo)
        texto = p.stderr.decode(errors="replace")
        if p.returncode:
            raise RuntimeError(texto.strip().splitlines()[-1])
        return texto

    resumen = lanzar("-af", "ebur128=framelog=quiet", "-f", "null", "-").rsplit("Summary:", 1)[1]
    volumen = float(re.search(r"I:\s+(-?[\d.]+)", resumen)[1])
    pico = 20 * float(np.log10(np.abs(muestras).max()))
    nuevo = destino.with_suffix(".nuevo.ogg")
    try:
        lanzar("-af", f"volume={min(-14 - volumen, -1.5 - pico):.2f}dB", "-c:a", "libvorbis", "-q:a", "6", str(nuevo))
        os.replace(nuevo, destino)
    finally:
        nuevo.unlink(missing_ok=True)


def buscar_audios(juegos: list[Path]) -> tuple[dict, set]:
    """id -> (es la corta, archivo), la versión de juego antes que la corta; y las que debería haber."""
    mejor, todas = {}, set()
    for persistent in juegos:
        _, indice = abrir_indice(persistent)
        awb = {n.rsplit("/", 1)[1].lower(): persistent / "dat" / h[:2] / h
               for n, h in indice.execute("select n,h from a where n like 'sound/%.awb'")}
        indice.close()
        for i, *hojas in abrir_master(persistent).execute(
                "select music_id, bgm_cuesheet_name_gamesize, bgm_cuesheet_name_short from jukebox_music_data"):
            todas.add(i)
            for corta, hoja in enumerate(hojas):
                ruta = awb.get(f"{hoja}.awb".lower())
                if ruta and ruta.exists() and (i not in mejor or corta < mejor[i][0]):
                    mejor[i] = corta, ruta
    return mejor, todas


def extraer_musica(args) -> int:
    """musica/<id>.ogg con todas las canciones de la caja que haya en el disco, de cualquiera de los dos juegos."""
    ffmpeg = shutil.which("ffmpeg")
    if not ffmpeg:
        raise SystemExit("Para la música hace falta ffmpeg:  winget install Gyan.FFmpeg")
    mejor, todas = buscar_audios([elegir_juego(args)[0]] if args.datos or args.juego else buscar_juegos())
    carpeta = Path(args.salida).resolve() / "musica"
    carpeta.mkdir(parents=True, exist_ok=True)
    tareas = [(i, r, carpeta / f"{i}.ogg") for i, (_, r) in sorted(mejor.items())]
    tareas = [t for t in tareas if args.forzar or not t[2].exists()]
    if args.limite:
        tareas = tareas[:args.limite]
    cortas = sorted(i for i, (corta, _) in mejor.items() if corta)
    print(f"  música: {len(mejor)} canciones ({len(cortas)} solo en versión corta: {cortas}), {len(tareas)} por extraer")
    if sin := sorted(todas - set(mejor)):
        print(f"  sin descargar en el juego: {sin}")
    if args.listar:
        return 0
    fallos = 0
    with ProcessPoolExecutor(args.procesos) as grupo:
        en_marcha = {grupo.submit(convertir_cancion, ffmpeg, r, d): i for i, r, d in tareas}
        for n, f in enumerate(as_completed(en_marcha), 1):
            if e := f.exception():
                fallos += 1
                print(f"  FALLO {en_marcha[f]}: {e}")
            elif n % 20 == 0 or n == len(tareas):
                print(f"  {n}/{len(tareas)}", flush=True)
    print(f"Listo: {len(tareas) - fallos} canciones en {carpeta}")
    return 1 if fallos else 0


def ritmo(awb: Path) -> np.ndarray:
    """Los golpes de una canción, 200 veces por segundo: sirven para ver dónde coinciden dos versiones."""
    subclave, datos = leer_awb(awb.read_bytes())
    hz, x = decodificar_hca(datos, CLAVE_AUDIO, subclave)
    n = hz // 200
    x = x.mean(1)[:len(x) // n * n].reshape(-1, n)
    golpes = np.maximum(np.diff(np.log(1e-4 + np.sqrt((x ** 2).mean(1)))), 0)
    return golpes - golpes.mean()


def desfase(ident: int, awb: dict[str, Path], de_la_caja: Path) -> float | None:
    """Los tiempos de las letras son los del concierto, que empieza antes o después que la versión de la caja.
    Los segundos que hay que sumarles; `None` si no se puede saber."""
    ya = json.loads(Path(__file__).with_name("desfases.json").read_text("utf-8"))
    if str(ident) in ya:
        return ya[str(ident)]
    bases = sorted((n for n in awb if re.match(rf"snd_bgm_live_{ident}_oke", n) and awb[n].exists()), key=lambda n: (len(n), n))
    if not bases:
        return None
    a, b = ritmo(de_la_caja), ritmo(awb[bases[0]])
    n = 1 << (len(a) + len(b)).bit_length()

    def donde(trozo):
        i = int(np.fft.irfft(np.fft.rfft(a, n) * np.conj(np.fft.rfft(trozo, n)), n).argmax())
        return (i if i < n // 2 else i - n) / 200
    todo, trozos = donde(b), []
    for k in range(4):  # por partes: si son de verdad la misma, casi todas dicen lo mismo
        trozo = np.zeros_like(b)
        trozo[k * len(b) // 4:(k + 1) * len(b) // 4] = b[k * len(b) // 4:(k + 1) * len(b) // 4]
        trozos.append(donde(trozo))
    return todo if sum(abs(t - todo) < 0.15 for t in trozos) >= 3 else None


def buscar_letras(juegos: list[Path]) -> list[str]:
    hay = []
    for persistent in juegos:
        _, indice = abrir_indice(persistent)
        hay += [n for n, h in indice.execute("select n,h from a where n like 'live/musicscores/%_lyrics'") if (persistent / "dat" / h[:2] / h).exists()]
        indice.close()
    return hay


def letra_del_juego(ident: int) -> list[dict] | None:
    """Los versos con el segundo en que empiezan en la caja: en el original si está el juego de Japón, y la
    traducción oficial si está Global. Los vacíos son pausas."""
    textos, awb = {}, {}
    juegos = buscar_juegos()
    for persistent in juegos:
        region, indice = abrir_indice(persistent)
        for n, h, e in indice.execute("select n,h,e from a where n=? or n like 'sound/%.awb'", (f"live/musicscores/m{ident}/m{ident}_lyrics",)):
            if n.startswith("sound/"):
                awb.setdefault(n.rsplit("/", 1)[1].lower(), persistent / "dat" / h[:2] / h)
                continue
            for o in UnityPy.load(leer_asset(str(persistent), Asset(n, h, e)) or b"").objects:
                if o.type.name == "TextAsset" and region not in textos:
                    filas = (x.partition(",") for x in o.read().m_Script.lstrip("\ufeff").splitlines()[1:])
                    textos[region] = {int(t): v.replace("\\n", " ").replace("[COMMA]", ",").strip() for t, _, v in filas if t.isdigit()}
        indice.close()
    audio = buscar_audios(juegos)[0].get(ident)
    if not textos or not audio or audio[0]:  # con la versión corta no cuadraría
        return None
    mas = desfase(ident, awb, audio[1])
    if mas is None:
        return None
    base, oficial = textos.get("jp") or textos["global"], textos.get("global", {})
    return [{"segundo": round(t / 1000 + mas, 2), "texto": v, "oficial": oficial.get(t, "")} for t, v in sorted(base.items())]


def con_dependencias(n: str, assets: dict, deps: dict) -> list[Asset]:
    cierre, pendientes = {n: None}, [n]
    while pendientes:
        for d in deps.get(pendientes.pop(), ()):
            if d in assets and d not in cierre and d != "shader" \
                    and not d.startswith(("3d/motion/", "3d/animator/")):
                cierre[d] = None
                pendientes.append(d)
    return [assets[x] for x in cierre]


def preparar_tareas(args, assets, deps, nombres, salida: Path) -> list[dict]:
    patrones = [(t, re.compile(TIPOS[t])) for t in args.tipo if TIPOS[t]]
    sueltas = collections.defaultdict(list)
    for n, a in assets.items():
        if "/textures/" in n and n.startswith("3d/chara/"):
            sueltas[n.split("/textures/")[0]].append(a)
        elif "/textures/" in n and (m := ESCENARIO.match(n)):
            sueltas[m[1]].append(a)
    filtros = [f.lower() for f in args.filtro]
    tareas, con_variantes = [], set()
    for n in sorted(assets):
        carpeta, base = n.rsplit("/", 1) if "/" in n else ("", n)
        if not base.startswith(("pfb_", "pfbl_")) or "/clothes/" in n:
            continue  # clothes/ son físicas de tela, sin malla
        tipo = next((t for t, p in patrones if p.match(n)), None)
        if not tipo:
            continue
        ident = re.search(r"(?:bdy|chr|mchr|mbdy)(\d{4})_", base)
        quien = nombres.get(ident[1], "") if ident else ""
        if filtros and not any(f in n.lower() or f in quien.lower() for f in filtros):
            continue
        relativo = re.sub(r"^(sourceresources/)?3d/(chara/mini/|chara/|env/)?", "", carpeta)
        partes = relativo.split("/")
        if quien:
            partes[-1] += f" ({quien})"
        lugar = ESCENARIO.match(n)
        propias = sueltas.get(lugar[1] if lugar else carpeta, [])
        destino = salida / tipo / Path(*partes) / f"{base.split('_', 1)[1]}.glb"
        # las variantes son comunes a la carpeta: solo las guarda su primer modelo
        variantes = args.variantes and destino.parent not in con_variantes
        con_variantes.add(destino.parent)
        tareas.append({"nombre": n, "tipo": tipo, "personaje": quien,
                       "assets": con_dependencias(n, assets, deps),
                       "sueltas": [a for a in propias if lugar or re.search(r"(_diff|_cheek0)$", a.nombre)],
                       "variantes": propias if variantes else [], "mapas": args.mapas,
                       "destino": destino})
    return tareas


def elegir_juego(args) -> tuple[Path, str, object]:
    if args.datos:
        p = carpeta_persistent(Path(args.datos))
        if not p:
            raise SystemExit(f"En {args.datos} no encuentro los datos del juego (Persistent\\meta y dat).")
        return p, *abrir_indice(p)
    juegos = [(p, *abrir_indice(p)) for p in buscar_juegos()]
    if args.juego:
        juegos = [j for j in juegos if j[1] == args.juego]
    if not juegos:
        raise SystemExit("No encuentro el juego instalado. Indica su carpeta con --datos.")
    if len(juegos) == 1 or args.juego:
        return juegos[0]
    print("He encontrado varias instalaciones:")
    for i, (p, region, _) in enumerate(juegos, 1):
        print(f"  {i}. [{region}] {p}")
    if not sys.stdin.isatty():
        raise SystemExit("Elige una con --juego global, --juego jp o --datos RUTA.")
    while True:
        try:
            r = input("¿Cuál uso? Número: ").strip()
        except (EOFError, KeyboardInterrupt):
            raise SystemExit("\nElige una con --juego global, --juego jp o --datos RUTA.") from None
        if r.isdigit() and 1 <= int(r) <= len(juegos):
            return juegos[int(r) - 1]


def argumentos():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--juego", choices=list(CLAVES_INDICE), help="qué versión instalada usar")
    ap.add_argument("--datos", help="carpeta del juego, *_Data o Persistent (si no se detecta sola)")
    ap.add_argument("--salida", default="modelos", help="carpeta de destino (por defecto: modelos)")
    ap.add_argument("--tipo", nargs="+", choices=list(TIPOS), default=TIPOS_POR_DEFECTO,
                    help="qué extraer (por defecto todo menos efectos, que casi nunca llevan malla)")
    ap.add_argument("--filtro", nargs="+", default=[], help="solo modelos o personajes que contengan este texto")
    ap.add_argument("--limite", type=int, help="máximo de modelos")
    ap.add_argument("--mapas", action="store_true", help="guardar también los mapas de sombra, brillo, etc. en PNG")
    ap.add_argument("--variantes", action="store_true",
                    help="guardar en PNG todas las texturas alternativas (tonos de piel, colas, mojado...)")
    ap.add_argument("--listar", action="store_true", help="solo mostrar qué hay, sin extraer")
    ap.add_argument("--forzar", action="store_true", help="volver a extraer lo que ya existe")
    ap.add_argument("--procesos", type=int, default=max(1, min(6, (os.cpu_count() or 2) // 2)))
    ap.add_argument("--servir", type=int, metavar="SEGUNDOS", help="uso interno de Umajukebox: sacar lo que vaya pidiendo")
    ap.add_argument("--para-la-app", action="store_true",
                    help="preparar los datos de Umajukebox con los juegos instalados (lo usa su asistente)")
    return ap.parse_args()


def para_la_app(args) -> int:
    """Lo que hace falta para Umajukebox. Las líneas con @ son para su asistente de primer arranque."""
    if args.datos and not carpeta_persistent(Path(args.datos)):
        print("@sin_juego", flush=True)
        return 3
    regiones = {}
    for p in [carpeta_persistent(Path(args.datos))] if args.datos else buscar_juegos():
        region, indice = abrir_indice(p)
        indice.close()
        regiones.setdefault(region, p)
    if not regiones:
        print("@sin_juego", flush=True)
        return 3
    fallo = 0
    for i, (region, p) in enumerate(regiones.items()):
        print(f"@fase {i} {len(regiones)} {region}", flush=True)
        fallo |= extraer(argparse.Namespace(**{**vars(args), "tipo": ["jukebox"], "datos": str(p), "forzar": True, "procesos": 2}))
    hay, todas = buscar_audios(list(regiones.values()))
    if sin := len(todas - set(hay)):
        print(f"@faltan {sin}", flush=True)
    return fallo


def servir(args):
    """Para la app, que va pidiendo por la entrada lo que se pone en pantalla («trajes/1001_30»): se saca
    en ese momento del juego a <salida>/<región>/ y se contesta «@ok» o «@no <por qué>».
    Detrás, separados por tabuladores, pueden ir el nombre con el que guardarlo y los mods: «asset|archivo».
    Con «mod», y un archivo detrás, contesta qué asset del juego sustituye."""
    persistent, region, indice = elegir_juego(args)
    assets, deps = leer_indice(indice)
    indice.close()
    master = abrir_master(persistent)
    comunes = assets, deps, nombres_personajes(persistent), master, leer_bailes(master, assets), Path(args.salida).resolve()
    iniciar_proceso(str(persistent), leer_shaders(str(persistent), assets.get("shader")))
    pedidos = queue.Queue()
    sys.stdin.reconfigure(encoding="utf-8")  # las rutas pueden llevar cualquier letra

    def escuchar():
        for linea in sys.stdin:
            pedidos.put(linea.strip())
        pedidos.put(None)
    threading.Thread(target=escuchar, daemon=True).start()
    while True:
        try:
            pedido = pedidos.get(timeout=args.servir)
        except queue.Empty:
            pedido = None  # nadie pide nada: se cierra para no gastar memoria
        if pedido is None:
            os._exit(0)  # sin esperar al hilo que escucha
        pedido, *resto = pedido.split("\t")
        if pedido == "mods":
            print("@ok", json.dumps(identificar_mods(json.loads(resto[0]), assets)), flush=True)
            continue
        carpeta, _, cual = pedido.partition("/")
        como = resto[0] if resto else cual
        _ctx["mods"], _ctx["imagenes"] = {}, {}
        for n, _, r in (x.partition("|") for x in resto[1:]):
            _ctx["imagenes" if n.startswith("imagen/") else "mods"][n.removeprefix("imagen/")] = Path(r)
        if carpeta == "letras":
            versos = letra_del_juego(int(cual))
            if versos:
                with escritura_segura(comunes[-1] / region / carpeta / f"{cual}.json") as f:
                    f.write(json.dumps(versos, ensure_ascii=False).encode())
            print("@ok" if versos else "@no sin letra", flush=True)
            continue
        ident = cual.split("_")[0]
        if carpeta == "normales":
            tareas = tareas_de_normales([f"normal{ident}"], *comunes[:4], comunes[-1],
                                       mas=((int(ident), cual.split("_")[1]),) if "_" in cual else ())
        else:
            tareas = tareas_de_bailes([ident], *comunes, uniforme=carpeta == "chibis", de_la_app=carpeta == "trajes")
        t = next((t for t in tareas if (t["destino"].parent.name, t["destino"].stem) == (carpeta, cual)), None)
        if not t:
            print("@no no está en el juego", flush=True)
            continue
        t["destino"] = comunes[-1] / region / carpeta / f"{como}.glb"
        r = procesar(t)
        print("@ok" if r["estado"] == "ok" else f"@no {r['estado']}: {' | '.join(r['avisos'])}".replace("\n", " "), flush=True)


def main() -> int:
    for flujo in (sys.stdout, sys.stderr):
        flujo.reconfigure(encoding="utf-8", errors="replace")
    args = argumentos()
    return servir(args) if args.servir else para_la_app(args) if args.para_la_app else extraer(args)


def extraer(args) -> int:
    if "musica" in args.tipo:
        args.tipo = [t for t in args.tipo if t != "musica"]
        codigo = extraer_musica(args)
        if codigo or not args.tipo:
            return codigo
    persistent, region, con = elegir_juego(args)
    print(f"Juego: {region}  ({persistent})")
    assets, deps = leer_indice(con)
    con.close()
    salida = Path(args.salida).resolve() / region
    if persistent.resolve() in salida.parents:
        raise SystemExit("La carpeta de salida no puede estar dentro de la del juego.")
    tareas = preparar_tareas(args, assets, deps, nombres_personajes(persistent), salida)
    de_la_caja = []
    master = None
    if {"bailes", "jukebox"} & set(args.tipo):
        try:
            master = abrir_master(persistent)
            bailes = leer_bailes(master, assets)
            nombres = nombres_personajes(persistent)
            comunes = [f.lower() for f in args.filtro], assets, deps, nombres, master, bailes, salida
            if "bailes" in args.tipo:
                tareas += tareas_de_bailes(*comunes)
            if "jukebox" in args.tipo:
                de_la_caja = tareas_de_personajes(*comunes)
                tareas += tareas_de_la_caja(assets, deps, salida) + ([] if args.para_la_app else de_la_caja)
        except sqlite3.Error as e:
            raise SystemExit(f"No puedo leer los bailes de la base de datos del juego (master.mdb): {e}")
    if args.limite:
        tareas = tareas[:args.limite]
    for tipo, n in collections.Counter(t["tipo"] for t in tareas).items():
        print(f"  {tipo}: {n} prefabs")
    if args.listar:
        sys.stdout.write("".join(f"{t['nombre']}  {t['personaje']}\n" for t in tareas))
        return 0

    hechos = [] if args.forzar else [t for t in tareas if t["destino"].exists()]
    if hechos:
        print(f"  {len(hechos)} ya estaban extraídos (usa --forzar para repetirlos,"
              " también si ahora quieres añadirles --mapas o --variantes)")
        ya = {t["nombre"] for t in hechos}
        tareas = [t for t in tareas if t["nombre"] not in ya]
    if not tareas:
        if "jukebox" in args.tipo and hechos:
            guardar_datos_jukebox(master, bailes, nombres, persistent, assets, salida / "jukebox", de_la_caja)
        print("Nada que hacer.")
        return 0

    salida.mkdir(parents=True, exist_ok=True)
    if master and any(t["tipo"] == "bailes" for t in tareas):
        guardar_canciones(master, bailes, salida / "bailes" / "canciones.csv")
    shaders = leer_shaders(str(persistent), assets.get("shader"))
    cuenta, inicio, ultimo = collections.Counter(), time.time(), 0.0
    informe = salida / f"informe_{time.strftime('%Y%m%d_%H%M%S')}.csv"
    with open(informe, "w", newline="", encoding="utf-8-sig") as f, \
            ProcessPoolExecutor(args.procesos, initializer=iniciar_proceso,
                                initargs=(str(persistent), shaders)) as pool:
        escritor = csv.writer(f, delimiter=";")
        escritor.writerow(["estado", "modelo", "mallas", "vertices", "archivo", "avisos"])
        cola, activos, lleno = iter(tareas), set(), False
        try:
            while True:
                # pocas en vuelo: así Ctrl+C responde y no se acumula memoria
                while not lleno and len(activos) < args.procesos * 3 and (t := next(cola, None)):
                    activos.add(pool.submit(procesar, t))
                if not activos:
                    break
                listos, activos = wait(activos, return_when=FIRST_COMPLETED)
                for r in (x.result() for x in listos):
                    cuenta[r["estado"]] += 1
                    escritor.writerow([r["estado"], r["nombre"], r["mallas"], r["vertices"],
                                       r["destino"] if r["estado"] == "ok" else "", " | ".join(r["avisos"])])
                total = sum(cuenta.values())
                if time.time() - ultimo > 2 or total == len(tareas):
                    ultimo = time.time()
                    print(f"\r{total}/{len(tareas)}  extraídos: {cuenta['ok']}  errores: {cuenta['error']}   ",
                          end="", flush=True)
                    if shutil.disk_usage(salida).free < 2 * 2**30 and not lleno:
                        lleno = True
                        print("\nQuedan menos de 2 GB libres en el disco: me detengo aquí.")
        except KeyboardInterrupt:
            print("\nDetenido. Vuelve a ejecutar el mismo comando para continuar.")
            pool.shutdown(wait=True, cancel_futures=True)
            return 130
    if "jukebox" in args.tipo:
        guardar_datos_jukebox(master, bailes, nombres, persistent, assets, salida / "jukebox", de_la_caja)
    print(f"\nTerminado en {time.time() - inicio:.0f} s: " + ", ".join(f"{n} {e}" for e, n in cuenta.items()))
    print(f"Modelos: {salida}\nInforme: {informe}")
    return 1 if cuenta["error"] or lleno else 0


if __name__ == "__main__":
    raise SystemExit(main())
