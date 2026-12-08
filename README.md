<div align="center">

<img src="docs/logo.svg" alt="Pathway to Glory: Reforged" width="820">

**A native HD reimplementation of the classic 2004 Nokia N-Gage turn-based WWII tactics game, written from scratch in Rust.**

[![Rust](https://img.shields.io/badge/Rust-1.100%2B-B7410E?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![macroquad](https://img.shields.io/badge/engine-macroquad%200.4-3B5B2E?style=for-the-badge)](https://macroquad.rs/)
[![Platform](https://img.shields.io/badge/platform-Windows-0078D4?style=for-the-badge&logo=windows&logoColor=white)](#building)
[![License: MIT](https://img.shields.io/badge/license-MIT-C9A227?style=for-the-badge)](LICENSE)

[![Missions](https://img.shields.io/badge/campaign-14%20missions-6B4F2A?style=flat-square)](#features)
[![Maps](https://img.shields.io/badge/skirmish-12%20maps-6B4F2A?style=flat-square)](#features)
[![Languages](https://img.shields.io/badge/languages-6-6B4F2A?style=flat-square)](#features)
[![Tests](https://img.shields.io/badge/tests-26%20passing-2E7D32?style=flat-square)](#testing)
[![Status](https://img.shields.io/badge/status-playable-2E7D32?style=flat-square)](#status)

[![Download](https://img.shields.io/github/v/release/sherkovpt/pathway-to-glory-reforged?style=for-the-badge&label=download&color=C9A227)](https://github.com/sherkovpt/pathway-to-glory-reforged/releases/latest)

<br>

<img src="docs/screenshots/hero-harz-farm.jpg" alt="Harz: Sturmpanzer, squad deployed by the farm" width="100%">

<sub><i>Harz: Sturmpanzer. Every map, unit and rule comes straight from the original game data, rendered in 2.5D HD.</i></sub>

</div>

---

## About

*Pathway to Glory* (RedLynx / Nokia, 2004) was one of the deepest tactics games ever made for a phone: squad-based, turn-based WWII combat with action points, overwatch, cover and a persistent campaign roster.

**Reforged** is a ground-up engine reimplementation for modern PCs. It reads the game's **original `data.pak`** (levels, sprites, textures, sounds, voices, rules and text) and runs it natively at high resolution, with a modern renderer and interface that keep the look and feel of the original.

> [!IMPORTANT]
> **No game data is included in this repository.** You need your own copy of the original N-Gage game to play. Only the engine source code lives here.

## Features

### Faithful to the original
- **The whole game:** all **14 campaign missions** (Sicily, Monte Cassino, Normandy, Remagen, Harz) and **12 skirmish / 2-player hot-seat maps**, including the original scripted triggers, objectives, reinforcements and allied NPC phases.
- **Original rules, read from `database.txt`:**
  - action points and gear weight;
  - stance-based interrupt ranges and angles, and overwatch;
  - per-weapon fire-rate limits;
  - vehicle AP and crew capacity;
  - reserves and rally points;
  - weapon skill growth, ranks and medals.
- **Original assets, decoded natively:**
  - the reverse-engineered `data.pak` archive hash;
  - `.tc` textures, `.eob` sprite animations, `.tee` levels with navmesh and heightmap, and `.spc` audio.
- **Persistent campaign:**
  - soldiers with individually rolled AP, HP and four weapon skills (light, heavy, sniper, grenade);
  - experience, promotions and the six original medals;
  - KIA replacements, nations and platoon emblems.
- **6 languages** with the original localisation tables and voice sets.

### Reforged
- **2.5D HD remaster:**
  - Real-ESRGAN 4x upscaled textures and sprites (generated locally from your own data);
  - an xBR upscaling shader;
  - terrain relief and directional shadows;
  - ambient occlusion and bloom;
  - trenches with real depth.
- **Premium interface**, redesigned in the spirit of the original:
  - menus and in-battle HUD;
  - a target-lock card with live hit chance and aim-AP control;
  - mission debriefs with promotions and awards.
- **Smart movement preview:**
  - A* pathfinding over the original navmesh, routing around rocks, houses and cliffs;
  - the route follows the terrain down into trenches;
  - it shows exactly where your AP run out.
- **Quality of life:**
  - mouse and keyboard controls, camera zoom and a full tactical battle map;
  - fullscreen, plus an instant toggle between the HD and classic look.

## Screenshots

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/main-menu.jpg" alt="Main menu and squad roster"><p align="center"><sub><b>HQ</b>: main menu and persistent squad roster</sub></p></td>
    <td width="50%"><img src="docs/screenshots/campaign.jpg" alt="Campaign briefing"><p align="center"><sub><b>Campaign</b>: 14 operations with original briefings</sub></p></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/target-lock.jpg" alt="Target lock card"><p align="center"><sub><b>Target lock</b>: hit chance, cover and aim AP</sub></p></td>
    <td width="50%"><img src="docs/screenshots/pathfinding.jpg" alt="Movement preview"><p align="center"><sub><b>Movement</b>: A* route over the original navmesh</sub></p></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/overlord-bunker.jpg" alt="Overlord: Sneak Through"><p align="center"><sub><b>Overlord</b>: Atlantic Wall bunker</sub></p></td>
    <td width="50%"><img src="docs/screenshots/village-assault.jpg" alt="Monte Cassino village"><p align="center"><sub><b>S. Europe</b>: village assault</sub></p></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/tactical-map.jpg" alt="Tactical battle map"><p align="center"><sub><b>Battle map</b>: fog of war and objectives</sub></p></td>
    <td width="50%"><img src="docs/screenshots/debrief.jpg" alt="Mission debrief"><p align="center"><sub><b>Debrief</b>: survivors, XP, promotions and medals</sub></p></td>
  </tr>
</table>

## Getting started

### Requirements
- Windows 10/11 with a GPU that supports OpenGL 3 (and Vulkan for the optional HD textures).
- **Your own copy** of the original *Pathway to Glory* N-Gage game files (`data.pak`, or a backup of the game card that contains it).

### Quick start: download
1. Download **`PathwayToGloryReforged-<version>-windows-x64.zip`** from the [latest release](https://github.com/sherkovpt/pathway-to-glory-reforged/releases/latest) and extract it anywhere.
2. Double-click **`Launcher.exe`**, pick your original game files, optionally generate the HD textures, and press **Play**.

The release already contains the compiled game, so nothing else needs to be installed. It contains **no original game data**.

### The launcher
The same launcher also works from a clone of this repository, where it builds the game from source: start it with `Launcher.bat` the first time (after the build, `Launcher.exe` appears next to it). It walks you through four steps:

<p align="center"><img src="docs/screenshots/launcher.png" alt="Reforged launcher" width="640"></p>

1. **Original game files.** Pick your `data.pak`, a folder that contains it (it searches for `system/apps/6r72/data.pak`) or a `.zip` backup. The file is checked and copied into the local `game/` folder.
2. **Build the game** (source checkout only). Compiles the engine with Rust. If Rust is missing, the launcher offers to run the official installer (`rustup`).
3. **HD textures (optional).** Downloads [Real-ESRGAN ncnn-vulkan](https://github.com/xinntao/Real-ESRGAN) (checksum-verified) and upscales every texture and sprite 4x from your own data. It takes about 15–30 minutes on a mid-range or better GPU (several hours on integrated graphics), shows progress with an estimate of the time left, and can be stopped and resumed at any time.
4. **Play.**

Everything stays on your PC: the launcher never uploads anything, and the `game/` folder (game data, HD textures, saves) is excluded from git.

### Manual build
```bash
cd ptg_reforged
cargo build --release
# copy target/release/ptg_reforged.exe next to your `system/` folder and run it
```

Reforged looks for the original archive at `system/apps/6r72/data.pak` and for HD textures in `assets_hd/overrides/`, either next to the executable or up to three folders above it:

```text
<game folder>/
├── PathwayToGloryReforged.exe
├── system/apps/6r72/data.pak        ← from your original game
└── assets_hd/overrides/             ← optional, generated HD textures
```

The launcher steps are also available from the command line:

```bash
PathwayToGloryReforged.exe --check-data <path to data.pak>
PathwayToGloryReforged.exe --generate-hd --realesrgan <folder with realesrgan-ncnn-vulkan.exe>
```

## Controls

| Input | Action |
|---|---|
| **WASD / Arrows / Middle-drag** | Pan the camera |
| **Mouse wheel** | Zoom (or adjust aim AP while a target is locked) |
| **Left-click ground** | Move the selected soldier or vehicle |
| **Left-click enemy** | Lock target, then **Up/Down** to spend aim AP and **Enter** to fire |
| **Right-click** | Cancel lock / back to move |
| **Tab / 1–5** | Next soldier / weapon slot |
| **Z / X / C** | Stand / crouch / prone |
| **F / L** | Fire mode / set overwatch direction |
| **R / E** | Reload (3 AP) / mount or exit vehicle |
| **B / Space / Enter** | Battle map / centre unit / end turn |
| **F2 / F3 / F11 / Esc** | HD filter / mute / fullscreen / pause |

## Project layout

```text
ptg_reforged/src/
├── assets/     data.pak archive, .tc / .eob / .tee / .spc decoders, database & text tables
├── game/       battle world, rules, units, AI, campaign & save system
├── render/     2.5D battle renderer, HD shaders, slideshows
├── ui/         menus, HUD, debrief, shared "concrete & brass" skin
├── audio/      music, voices and effects
├── bin/launcher.rs  Launcher.exe (opens the setup launcher without a console)
├── cli.rs      launcher modes (--check-data, --generate-hd)
├── hd_pipeline.rs  Real-ESRGAN HD texture generation
└── main.rs     app loop, input and the test suite
ptg_reforged/res/  app icon (embedded by build.rs)
tools/launcher/ setup launcher (started by Launcher.exe / Launcher.bat)
tools/          offline helpers (HD asset export)
```

## Testing

```bash
cd ptg_reforged
cargo test --release      # 26 tests: archive, all 26 maps, rules, combat, campaign, win conditions, data references
cargo clippy --release --all-targets
```

There is also a long-running **soak test** in which the AI plays every map to the end while engine invariants are checked on every tick: AP/HP bounds, vehicle crew consistency, units on walkable ground, no stalls or panics. `SOAK_CHAOS=1` adds a randomised human player.

```bash
SOAK_SEEDS=4 cargo test --release soak_ai_vs_ai_all_maps -- --ignored --nocapture
```

## Status

The full campaign and all skirmish maps are playable from start to finish. The game is under active development, so expect polish and balance changes.

## Legal

*Pathway to Glory* and all of its content (art, audio, levels, text and trademarks) are the property of their respective owners (RedLynx / Nokia). This is an independent, non-commercial fan project. It is **not affiliated with or endorsed by** them, it ships **no original game assets**, and it requires a legally obtained copy of the original game to run. Screenshots are shown for identification and illustration only.

The engine source code in this repository is released under the [MIT License](LICENSE). The project logo (`docs/logo*.svg`) is original artwork made for Reforged; its lettering uses [Black Ops One](https://fonts.google.com/specimen/Black+Ops+One) (SIL Open Font License 1.1).
