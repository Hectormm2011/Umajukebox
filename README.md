# Umajukebox

*[Léelo en español](LEEME.md)*

The jukebox from Umamusume: Pretty Derby, on your Windows desktop. Request songs from the game, YouTube Music, Spotify or your
own files, and a chibi dances to them.

- **Every song, dance, character and outfit** in your copy of the game, chibi or full size.
- **Synced lyrics** on the jukebox screen, with romaji and translation.
- **Playlists** that mix songs from anywhere, with shuffle and loop.
- **Mods**: your own models (`.glb`, `.vrm`, `.blend`, `.fbx`, `.pmx`…), and mods made for the game (`.zip`, `.7z`, `.rar` or folders).
- **Friends**: add each other by ID, send playlists and now and then get each other's songs.
- In English, Spanish and Japanese.

## Install

You need Windows 10 or 11 (64-bit) and **Umamusume: Pretty Derby from Steam** (Global or Japan), opened at least once.

1. Download `Umajukebox.msi` from the [latest release](../../releases/latest) and open it. It doesn't need administrator rights.
   Windows may warn you that it doesn't know the publisher, because the installer isn't signed: **More info → Run anyway**.
2. The first time, choose your language, press **Start** and wait a few seconds.

Nothing from the game is included: models and songs are read from your own copy, which is never modified, so keep it installed.
When the game updates: Menu → **Look for new content**.

## Versions

New versions show up in the Menu, and install with one click. Your playlists, history, friends and mods are kept.

**[All versions](../../releases)**, each with its installer · [What changed in each one](CHANGELOG.md)

## Mods

Menu → **Mods**, or just drop them on the window: loose files, folders, `.zip`, `.7z` or `.rar`, also one inside another.

| File | What it does |
|---|---|
| `.glb`, `.vrm`, `.gltf`, `.blend`, `.fbx`, `.pmx`, `.pmd`, `.dae`, `.obj` | A new character, a new outfit for someone, or a replacement. It dances if its skeleton is humanoid (VRM, Mixamo, Blender, Unity, MMD names…); `.obj` files have no skeleton, so they stand still |
| Modded game files (UnityFS, such as `pfb_bdy1017_00`) | It knows which character and outfit they're for. Use them as an extra outfit or replace the original |
| Textures as images (`tex_bdy1017_00_diff.png`) | Replace the one with that name |

Game mods are read however they come: with the game's folders (`assets/3d/chara/…`), all together, named with the game's codes
(`dat`) or with any other name; encrypted or not; with `setting.json`, `meta.json` or `umml-mod.json`. If a mod has several versions
or options, each one is listed and only the default one is on. Sounds, menus and backgrounds are ignored: only characters change.

**Save the dancer** exports the current model as `.glb`, to edit it in Blender.
`.blend`, `.fbx` and the rest are converted when you add them, without having Blender: add their textures too, in the same folder or archive.
From a `.blend` it reads the model, the skeleton and each material's colour or texture, but not Blender's effects (outlines, lights, node-made textures).
Not supported: facial expressions and cloth physics on your own models.

If an archive has a password or won't open, extract it and drop the folder.

## Lyrics

Press **Lyrics** on the screen. They come from the game itself, YouTube Music, [LRCLIB](https://lrclib.net) or a `.lrc` file next to your song.
Many songs in the game are shortened versions: if the lyrics drift, click the line being sung and they'll sync from there.

## Friends

Menu → **Friends**: create your ID, send it to your friend and add theirs. Messages go through [ntfy.sh](https://ntfy.sh), are end-to-end
encrypted and arrive if the other person opens the app within 12 hours. Files from your PC are never sent.

## Spotify

Controlling Spotify Premium needs your own (free) Client ID:

1. Go to https://developer.spotify.com/dashboard and press **Create app**.
2. Set the **Redirect URI** to `http://127.0.0.1:8898/callback` and tick **Web API**.
3. Paste the **Client ID** in Request Song → Spotify → Connect.

With Spotify Free, or any other player, the jukebox shows and controls whatever is playing.

## What it connects to

There is no account, no telemetry and no server of ours. The app talks to:

- **YouTube Music**: searching, playing, like counts and lyrics.
- **LRCLIB** and **Google Translate**: only with lyrics turned on. They receive the song's title and artist, and the lyrics to translate.
- **ntfy.sh**: only once you create your friend ID.
- **Spotify**: only if you connect it.
- **GitHub**: once a day, to look for new versions. You can turn it off in the Menu.

YouTube Music and Google Translate are used the way their own apps and extensions do, without an official API, so they may stop working one day.

## Build it

[Rust](https://rustup.rs) (`stable-x86_64-pc-windows-gnu` with the `x86_64-pc-windows-gnullvm` target) and Python 3.13. No Visual Studio needed.

```powershell
rustup target add x86_64-pc-windows-gnullvm
powershell -ExecutionPolicy Bypass -File compilar.ps1
py -3.13 -m venv .venv
.venv\Scripts\pip install -r requirements.txt
.venv\Scripts\python extraer_modelos.py --para-la-app
```

Then open `Umajukebox.exe`. `.venv\Scripts\python crear_instalador.py` builds the `.msi`. The code and its comments are in Spanish.

## Legal

A fan project. Umamusume: Pretty Derby and everything in it belong to Cygames, Inc., which has nothing to do with this app and doesn't endorse it.

The code is under the [MIT licence](LICENSE). `japones/ipadic.bin` comes from [IPADIC](japones/IPADIC-COPYING.txt). Reading the game's files was
possible thanks to what [UmaViewer](https://github.com/katboi01/UmaViewer), [UnityPy](https://github.com/K0lb3/UnityPy) and
[vgmstream](https://github.com/vgmstream/vgmstream) have published.
