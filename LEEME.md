# Umajukebox

*[Read it in English](README.md)*

La caja de música de Umamusume: Pretty Derby en el escritorio de Windows. Pides canciones del juego, de YouTube Music, de Spotify o de
tu PC, y una chibi las baila.

## Instalarla

Hace falta Windows 10 u 11 de 64 bits y el **Umamusume: Pretty Derby de Steam** (Global o Japón), abierto al menos una vez.

1. Descarga `Umajukebox.msi` de la [última versión](../../releases/latest) y ábrelo. No pide permisos de administrador. Windows puede
   avisar de que no conoce al autor, porque el instalador no está firmado: **Más información → Ejecutar de todas formas**.
2. La primera vez, elige el idioma, pulsa **Empezar** y espera unos segundos.

No lleva nada del juego: los modelos y las canciones se leen de tu copia, que no se toca, así que tiene que seguir instalada. Cuando el
juego se actualice: Menú → **Buscar novedades en el juego**.

## Versiones

Las versiones nuevas salen en el Menú y se instalan con un clic. Tus playlists, historial, amigos y mods se quedan como están.

**[Todas las versiones](../../releases)**, cada una con su instalador · [Qué cambió en cada una](CHANGELOG.md)

## Pedir canciones

La ventana de pedir es como la del juego: arriba, la canción marcada; debajo, de dónde sale la música, y las carátulas.

- El botón redondo verde la pone ya. **Pedir canción**, o doble clic en la carátula, la pone en la cola.
- En **Cola**, la X roja la quita. **Bucle** repite la que suena.
- **Umazing!** se le da una vez a cada canción mientras suena, y pasa a **Umazed!** El número de al lado son los «me gusta» que tiene en
  YouTube, más los que le des tú aquí (los tuyos no se mandan a YouTube).
- Al vaciarse la cola se hace el silencio. Con **Peticiones de las demás** encendido, sigue sola con canciones de tu historial y te llegan
  las de tus amigos.

## Letra

El botón **Letra**, en la pantalla de la caja, la pone en lugar de la carátula y va con la canción. **Romaji** escribe en nuestras letras lo
que está en japonés, y **Traducir** la pasa al idioma de la app.

Sale del propio juego, de YouTube Music, de [LRCLIB](https://lrclib.net) o de un `.lrc` que tengas junto a la canción. Muchas canciones del
juego son versiones recortadas: si la letra no va con la música, pulsa el verso que se está cantando y seguirá desde ahí.

## Playlists

En Pedir canción → **Playlists**:

- Pega el enlace de una de YouTube Music (pública u oculta) o de Spotify (conectado) y pulsa **Añadir**. Con ⟳ se vuelve a leer.
- O escribe un nombre para hacer la tuya. Mete canciones de cualquier pestaña con el **+** que hay junto a la canción elegida, o de tu PC
  con **+ Archivos** y **+ Carpeta**. También puedes arrastrarlas.
- **Poner** la empieza, **Aleatorio** la pone sin orden y **A la cola** la deja para después. En **Mi PC** están los mismos botones para
  toda tu carpeta, y **+ Playlist**, que la guarda como playlist.

## Personajes y aspecto

Todo está en el **Menú**:

- **Modelos**: *Chibi* o *Normal* (cuerpo entero, cada una con su estatura). Los personajes no jugables no tienen chibi en el juego: en el
  modo chibi salen con su modelo normal en pequeño.
- **Cambiar traje**: el uniforme o cualquiera de los suyos. Se recuerda el de cada una.
- **Elegir baile**: uno fijo, o que vaya cambiando solo.
- **Fondo en pantalla completa**: una imagen tuya, que se ve a los lados de la caja (F11).
- **Idioma**: español, inglés o japonés. El juego no está en español: los nombres y los comentarios salen como en la versión inglesa.

## Extensiones

Menú → **Extensiones** le pone extensiones de Chrome al navegador que hace sonar YouTube Music. El botón de la Chrome Web Store solo funciona
en Chrome y Edge: instálala allí, vuelve al panel y pulsa **Añadir**. También valen archivos `.zip` y `.crx` y carpetas. No se actualizan
solas: cuando tu navegador tenga otra versión, saldrá **Actualizar**. Las muy grandes gastan bastante memoria: AdBlock, unos 500 MB.

## Mods

Menú → **Mods**, o arrástralos a la ventana: archivos sueltos, carpetas, `.zip`, `.7z` o `.rar`, también uno dentro de otro.

| Archivo | Para qué sirve |
|---|---|
| `.glb`, `.vrm`, `.gltf`, `.blend`, `.fbx`, `.pmx`, `.pmd`, `.dae`, `.obj` | Un personaje nuevo, un traje nuevo para alguien o un sustituto. Baila si su esqueleto es de persona (VRM, Mixamo, Blender, Unity, MMD…); los `.obj` no llevan esqueleto y se quedan quietos |
| Archivos modificados del juego (UnityFS, como `pfb_bdy1017_00`) | Sabe solo de qué personaje y traje son. Pueden ser un traje más o sustituir al original |
| Texturas en imagen (`tex_bdy1017_00_diff.png`) | Cambian la que se llama así |

Los mods del juego se leen vengan como vengan: con las carpetas del juego (`assets/3d/chara/…`), todos juntos, con los códigos del
juego (`dat`) o con cualquier otro nombre; cifrados o sin cifrar; con `setting.json`, `meta.json` o `umml-mod.json`. Si un mod trae varias
versiones u opciones, salen todas y solo está encendida la de fábrica. Los sonidos, menús y fondos se ignoran: solo cambian los personajes.

**Guardar el que baila** guarda el modelo como `.glb` para cambiarlo con Blender. Los `.blend`, `.fbx` y demás se convierten solos al
añadirlos, sin tener Blender: mete también sus texturas, en la misma carpeta o comprimido. De un `.blend` se leen el modelo, el esqueleto y los
colores o texturas de cada material; los efectos de Blender (contornos, luces, texturas hechas con nodos) no. Los modelos propios no cambian de
cara ni mueven la ropa. Si un comprimido tiene contraseña o no se abre, descomprímelo y arrastra la carpeta.

## Amigos

Menú → **Amigos**: crea tu ID, pásaselo a tu amigo y añade el suyo. Podéis mandaros playlists, y a veces lo que ponga uno le
llega al otro si tiene encendidas las **Peticiones de las demás**. Los mensajes pasan por [ntfy.sh](https://ntfy.sh) cifrados de extremo a
extremo, y llegan si el otro abre la app en las 12 horas siguientes. Los archivos de tu PC no se envían.

## Qué puede hacer con cada servicio

| Servicio | Buscar y elegir | Pausar y saltar | Qué hace falta |
|---|---|---|---|
| YouTube Music | Sí, y pegar enlaces | Sí | Nada. Sin Premium salen anuncios: cuando se pueden saltar, el botón sale en una esquina de la carátula |
| Spotify Premium | Sí, y ver tus listas | Sí | Tu propio Client ID (gratis, abajo) |
| Spotify gratis | No: Spotify no lo permite | Sí | Tener Spotify sonando |
| Archivos del PC | Sí: mp3, flac, ogg, wav, m4a, aac | Sí | Elegir la carpeta |
| Cualquier otro programa | No | Sí, si el programa lo permite | Que esté sonando |

Para conectar Spotify Premium:

1. Entra en https://developer.spotify.com/dashboard y pulsa **Create app**.
2. En **Redirect URI** pon `http://127.0.0.1:8898/callback` y marca **Web API**.
3. Copia el **Client ID** en la app: Pedir canción → Spotify → Conectar.

YouTube Music suena en un navegador oculto, que solo está abierto mientras hace falta. La primera vez pregunta por las cookies: la app
rechaza las opcionales por ti. Si prefieres elegir tú, abre su ventana desde la app antes de pedir la primera canción.

## Atajos

- Espacio: parar o seguir. Esc: cerrar la ventana abierta. F11: pantalla completa.
- Pulsar la chibi: elegir quién baila.
- La barra naranja mueve la canción; la azul, el volumen.

## Con qué se conecta

No hay cuentas, ni estadísticas de uso, ni servidor nuestro. La app habla con:

- **YouTube Music**: buscar, poner canciones, los «me gusta» y las letras.
- **LRCLIB** y **Google Translate**: solo con la letra encendida. Reciben el título y el artista, y la letra que hay que traducir.
- **ntfy.sh**: solo si creas tu ID de amigo.
- **Spotify**: solo si lo conectas. El permiso se guarda en el Administrador de credenciales de Windows.
- **GitHub**: una vez al día, por si hay versión nueva. Se puede quitar en el Menú.

YouTube Music y Google Translate se usan como lo hacen sus propias apps, sin una vía oficial: puede que un día dejen de funcionar.

## Compilarla

[Rust](https://rustup.rs) (`stable-x86_64-pc-windows-gnu`, con el destino `x86_64-pc-windows-gnullvm`) y Python 3.13. No hace falta Visual Studio.

```powershell
rustup target add x86_64-pc-windows-gnullvm
powershell -ExecutionPolicy Bypass -File compilar.ps1
py -3.13 -m venv .venv
.venv\Scripts\pip install -r requirements.txt
.venv\Scripts\python extraer_modelos.py --para-la-app
```

Y abre `Umajukebox.exe`. El instalador se hace con `.venv\Scripts\python crear_instalador.py`. Lo que la app recuerda está en `datos\`.

`extraer_modelos.py` también sirve suelto, para sacar los modelos del juego a `.glb`: `--help` dice cómo.

En español y en inglés, lo que aún no ha salido en Global está traducido en `traducciones_en.json`, que se puede corregir.

## Legal

Es un proyecto de aficionados. Umamusume: Pretty Derby y todo lo suyo es de Cygames, Inc., que no tiene nada que ver con esta app ni la avala.

El código tiene [licencia MIT](LICENSE). `japones/ipadic.bin` sale de [IPADIC](japones/IPADIC-COPYING.txt). Leer los archivos del juego ha sido
posible gracias a lo que han publicado [UmaViewer](https://github.com/katboi01/UmaViewer), [UnityPy](https://github.com/K0lb3/UnityPy) y
[vgmstream](https://github.com/vgmstream/vgmstream).
