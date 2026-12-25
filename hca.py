"""Decodificador de CRI HCA 2.0 y 3.0, el formato de la música del juego.

ffmpeg no sirve: solo entiende hasta la 2.0, y las canciones del juego son 3.0 (salen distorsionadas).
"""
import struct
import numpy as np

BITS_MAXIMOS = np.array([0, 2, 3, 3, 4, 4, 4, 4, 5, 6, 7, 8, 9, 10, 11, 12])
RESOLUCION = np.array([14] * 6 + [13] * 6 + [12] * 6 + [11] * 6 + [10] * 7 + [9] * 6 + [8] * 6 + [7, 6, 6, 5, 4, 4, 4, 3, 3, 3] + [2] * 4 + [1] * 9)
ESCALA = np.sqrt(128) * 2.0 ** (53 / 128 * (np.arange(64) - 63))
PASO = np.array([1] + [2 / (2 * r + 1) for r in range(1, 8)] + [2 / (2 ** (r - 3) - 1) for r in range(8, 16)])
# Primera mitad de la ventana de la transformada; la otra se deduce, porque los cuadrados suman 1.
VENTANA = np.array([
    0.0006905341, 0.00197623, 0.003673861, 0.005724241, 0.008096701, 0.0107732, 0.0137425, 0.0169979,
    0.0205353, 0.02435291, 0.02845051, 0.0328291, 0.03749061, 0.04243791, 0.04767441, 0.05320431,
    0.05903212, 0.06516291, 0.07160202, 0.07835521, 0.08542852, 0.09282802, 0.10056, 0.108631,
    0.117048, 0.125817, 0.134944, 0.144437, 0.1543, 0.164539, 0.175161, 0.186169,
    0.197569, 0.209363, 0.221555, 0.234145, 0.247136, 0.2605261, 0.274313, 0.2884931,
    0.3030621, 0.3180121, 0.3333331, 0.3490151, 0.3650441, 0.3814031, 0.3980731, 0.4150341,
    0.4322601, 0.4497251, 0.4674001, 0.4852511, 0.5032451, 0.5213441, 0.5395091, 0.5576981,
    0.5758691, 0.5939781, 0.6119811, 0.6298312, 0.6474861, 0.6649001, 0.6820311, 0.6988381,
])
VENTANA = np.concatenate([VENTANA, np.sqrt(1 - VENTANA[::-1] ** 2)])
# Los coeficientes pequeños van con códigos de longitud variable: [resolución][bits leídos] -> (longitud, valor)
_c = [[(0, 0)], [(1, 0), (2, 1), (2, -1)], [(2, 0), (2, 1), (2, -1), (3, 2), (3, -2)]]
_c += [[(3 if r > 3 else 2, 0)] + [(3 if m <= {3: 3, 4: 3, 5: 2, 6: 1, 7: 0}[r] else 4, s * m) for m in range(1, r + 1) for s in (1, -1)] for r in range(3, 8)]
LARGO, VALOR = np.zeros((8, 16), int), np.zeros((8, 16), int)
for _r, _l in enumerate(_c):
    _i = 0
    for _n, _v in _l:
        for _ in range(2 ** (BITS_MAXIMOS[_r] - _n)):
            LARGO[_r, _i], VALOR[_r, _i] = _n, _v
            _i += 1
    assert _i == 2 ** BITS_MAXIMOS[_r], (_r, _i)


def tabla_cifrado(clave: int) -> np.ndarray:
    k = [((clave - 1) >> (8 * i)) & 255 for i in range(7)]
    semillas = [k[1], k[1] ^ k[6], k[2] ^ k[3], k[2], k[2] ^ k[1], k[3] ^ k[4], k[3], k[3] ^ k[2],
                k[4] ^ k[5], k[4], k[4] ^ k[3], k[5] ^ k[6], k[5], k[5] ^ k[4], k[6] ^ k[1], k[6]]

    def mezcla(x):
        m, a, x, s = (x & 1) << 3 | 5, x & 14 | 1, x >> 4, []
        for _ in range(16):
            x = (x * m + a) & 15
            s.append(x)
        return s
    base = [alto << 4 | bajo for alto, s in zip(mezcla(k[0]), semillas) for bajo in mezcla(s)]
    orden = [base[(17 * i) & 255] for i in range(1, 257)]
    return np.array([0] + [b for b in orden if b not in (0, 255)] + [255], np.uint8)


def decodificar_hca(datos: bytes, clave: int, subclave: int) -> tuple[int, np.ndarray]:
    """(frecuencia, muestras[n, canales]). Todas las tramas se leen a la vez, columna a columna."""
    version, cabecera = struct.unpack_from(">HH", datos, 4)
    limpia = bytes(b & 0x7F for b in datos[:cabecera])
    trozo = lambda n: datos[limpia.index(n) + 4:]
    fmt, comp = trozo(b"fmt\0"), trozo(b"comp")
    canales, hz, tramas = fmt[0], int.from_bytes(fmt[1:4], "big"), int.from_bytes(fmt[4:8], "big")
    retraso, relleno = struct.unpack_from(">HH", fmt, 8)
    tam, res_min, res_max, pistas, _, bandas, base, estereo, por_grupo, ms = struct.unpack_from(">H9B", comp)
    if version not in (0x200, 0x300) or canales != 2 or pistas != 1 or por_grupo or ms:
        raise ValueError(f"HCA de un tipo no previsto: {version:x} {comp[:12].hex()}")
    d = np.frombuffer(datos, np.uint8, tam * tramas, cabecera).reshape(tramas, tam)
    if subclave:
        clave = clave * (subclave << 16 | (~subclave & 0xFFFF) + 2) & (2**64 - 1)
    if limpia[limpia.index(b"ciph") + 5] == 56:
        d = tabla_cifrado(clave)[d]
    if (d[:, :2] != 255).any():
        raise ValueError("clave equivocada")
    d = np.pad(d, ((0, 0), (0, 4))).astype(np.uint32)
    ventanas = (d[:, :-3] << 24 | d[:, 1:-2] << 16 | d[:, 2:-1] << 8 | d[:, 3:]).ravel()
    fila = np.arange(tramas) * (tam + 1)
    pos = np.full(tramas, 16)

    def leer(n, si=True):
        """n bits de cada trama (n puede ser distinto en cada una); solo avanza donde `si`."""
        nonlocal pos
        n = np.where(si, n, 0)
        v = ventanas[fila + np.minimum(pos >> 3, tam)].astype(np.int64) << (pos & 7) & 0xFFFFFFFF
        pos = pos + n
        return v >> (32 - n)

    ruido = (leer(9) << 8) - leer(7)
    leidas = [base + estereo, base if estereo else bandas]
    factores, resol = np.zeros((2, tramas, 128), int), np.zeros((2, tramas, 128), int)
    reparto = np.full((tramas, 8), 7)
    for c in range(2):
        nb = leer(3)
        tope = (1 << nb) - 1
        v = leer(6, nb > 0)
        factores[c, :, 0] = v
        for i in range(1, leidas[c]):
            x = leer(np.where(nb >= 6, 6, nb))
            entero = (nb < 6) & (x == tope) & (nb > 0)
            y = leer(6, entero)
            v = np.where(nb == 0, 0, np.where(nb >= 6, x, np.where(entero, y, v + x - (tope >> 1))))
            if ((v < 0) | (v > 63)).any():
                raise ValueError("trama estropeada (factores)")
            factores[c, :, i] = v
        if c and estereo:
            v = leer(4)
            hay = v < 15
            if version == 0x200:
                reparto[:, 0] = v
                for i in range(1, 8):
                    reparto[:, i] = np.where(hay, leer(4, hay), 0)
            else:
                nb = np.where(hay, leer(2, hay), 0)
                reparto[:, 0] = np.where(hay, v, 7)
                tope = (2 << nb) - 1
                for i in range(1, 8):
                    x = leer(np.where(nb == 3, 4, nb + 1), hay)
                    entero = hay & (nb < 3) & (x == tope)
                    y = leer(4, entero)
                    v = np.where(nb == 3, x, np.where(entero, y, v + x - (tope >> 1)))
                    if ((v < 0) | (v > 15))[hay].any():
                        raise ValueError("trama estropeada (reparto)")
                    reparto[:, i] = np.where(hay, v, 7)
        n = np.arange(leidas[c])
        f = factores[c][:, n]
        curva = (ruido[:, None] + n >> 8) + 1 - (5 * f >> 1)
        r = np.where(curva < 0, 15, np.where(curva <= 65, RESOLUCION[np.clip(curva, 0, 65)], 0))
        resol[c][:, n] = np.where(f > 0, np.clip(r, res_min, res_max), 0)

    ganancia = ESCALA[factores] * PASO[resol]
    espectro = np.zeros((2, tramas, 8, 128))
    for s in range(8):
        for c in range(2):
            for i in range(leidas[c]):
                r = resol[c, :, i]
                n = BITS_MAXIMOS[r]
                antes = pos
                x = leer(n)
                corto = r < 8
                rc, xc = np.where(corto, r, 0), np.where(corto, x, 0)
                magnitud = x >> 1
                q = np.where(corto, VALOR[rc, xc], np.where(x & 1, -magnitud, magnitud))
                pos = antes + np.where(corto, LARGO[rc, xc], n - (magnitud == 0))
                espectro[c, :, s, i] = ganancia[c, :, i] * q
    if (pos > tam * 8 - 16).any():
        raise ValueError("trama estropeada (se pasa de largo)")

    # Las bandas sin sitio para sus coeficientes se rellenan con otros de la misma trama, a su volumen.
    if res_min == 0:
        azar = np.random.default_rng(1)
        for c in range(2):
            validas, mudas = resol[c] > 0, (resol[c] == 0) & (factores[c] > 0)
            cuantas = validas.sum(1)
            orden = np.argsort(~validas, axis=1, kind="stable")
            t, b = np.nonzero(mudas & (cuantas > 0)[:, None])
            for s in range(8):
                de = orden[t, (azar.random(len(t)) * cuantas[t]).astype(int)]
                k = np.maximum(factores[c, t, b] - factores[c, t, de] + 62, 0)
                espectro[c, t, s, b] = 2.0 ** (53 / 128 * (k - 62)) * espectro[c, t, s, de] * (k > 0)
    if estereo:
        izq = np.maximum(14 - reparto, 0) / 7
        altos = espectro[0, :, :, base:bandas].copy()
        espectro[0, :, :, base:bandas] = altos * izq[:, :, None]
        espectro[1, :, :, base:bandas] = altos * (2 - izq)[:, :, None]

    n = np.arange(128)
    dct = np.cos(np.pi / 128 * (n[:, None] + 0.5) * (n + 0.5)) / 8
    v = VENTANA
    x = espectro.reshape(2, -1, 128) @ dct
    ahora = np.concatenate([-x[:, :, 64:], x[:, :, :63:-1]], 2) * v
    luego = np.concatenate([x[:, :, 63::-1], x[:, :, :64]], 2) * v[::-1]
    ahora[:, 1:] += luego[:, :-1]
    return hz, ahora.reshape(2, -1).T[retraso:tramas * 1024 - relleno].astype(np.float32)
