# Minecraft for Switch 2

**Minecraft: Java Edition 26.3 for the Nintendo Switch 2, as native homebrew with online play.**

The source changes are in this repository and the setup program is on the [Releases](https://github.com/OverkillLabs3/horizon-nx2/releases) page.

<img src="assets/main-menu.jpg" alt="The main menu of Minecraft for Switch 2" width="960">

## How to play
1. Download `horizon-nx2-0.1.0.zip` from the [Releases](https://github.com/OverkillLabs3/horizon-nx2/releases) page, extract it, and run `horizon-nx2-setup-0.1.0.exe` on a Windows PC.
2. Put the console's SD card in the PC and press **Sign in with Microsoft and start**. Enter the code shown in your browser and sign in with the account that owns **Minecraft: Java Edition**. The program downloads the game from Mojang, prepares it and writes it to the card (about 5 minutes on a fast connection).
3. Put the card back in the console, hold **R** while starting any game to open the homebrew menu, and start **Minecraft**.

Nothing else to install. Your own files are never modified. The game's files are downloaded from Mojang onto your own computer and card.

You can also choose **Only make the files on this computer** in the setup program and copy the result to the root of the SD card yourself.

## Highlights
- Native Switch 2 homebrew: the whole game runs on the console, with no Java, no emulation and no streaming
- Singleplayer, survival and creative, and online play: sign in with your Microsoft account and join Java servers
- 1920x1080 with a 120 Hz output request, variable refresh rate and dynamic resolution
- **Joy-Con mouse:** slide a Joy-Con over a surface and use it as a mouse, in the game and in the menus. The controller keeps working at the same time
- Full controller support with on-screen button prompts
- The setup program checks that your account owns the game, and needs nothing else installed

## Controls
Controller play follows the on-screen prompts. The main ones:

| Input | What it does |
|---|---|
| A | jump |
| L3 | sprint |
| R3 | sneak |
| Y | open and close the inventory |
| X | swap hands |
| D-pad down | drop the item |
| D-pad right | radial menu |
| Joy-Con mouse, sliding | look around and move the menu cursor |

## Known issues
- **No HDR.** The Switch 2 graphics driver only offers standard colour, so the HDR option does nothing.
- **No 4K.** The game renders at 1920x1080 and the system scales it on a TV.
- Tested on one console and firmware, handheld only. Reports from other setups are welcome.
- The login saved on the card (`switch/horizon/account.json`, optional) is stored in plain text: anyone holding the card can use it. Leave it off on a shared card.

## What the setup program does
The source is in [`setup/`](setup), a small Rust program, and the download is built from it. It:
- opens the Microsoft sign-in page in your browser and shows you a code to enter there. It never sees your password. It then checks with Microsoft, Xbox and the Minecraft services (`login.microsoftonline.com`, `xboxlive.com`, `api.minecraftservices.com`) that the account owns Minecraft: Java Edition
- downloads the game's files, its libraries, sounds and textures, and Mojang's own Java runtime from Mojang's servers (`mojang.com` and `minecraft.net` addresses), and checks each file against the checksum Mojang publishes
- runs Horizon's own preparation tool, which is inside the program, using that Java runtime on your computer
- writes the result only to the SD card or folder you choose, and keeps its working files in `%LOCALAPPDATA%\HorizonNX2Setup`, which you can delete afterwards

It connects to nothing else, sends nothing about you anywhere, and installs nothing. Your sign-in token is only written to the card if you tick "Keep my login on the card".

## Notes
- You must own **Minecraft: Java Edition**. No Mojang files are included in this repository or in the download: the setup program fetches them from Mojang's servers.
- Requires a Nintendo Switch 2 running kaiHEN, with the homebrew menu, and a Windows PC with about 5 GB of free space for the one-time setup.
- SmartScreen may warn (*More info*, then *Run anyway*). Verify the download with `SHA256SUMS.txt`; the 0.1.0 zip has no detections on [VirusTotal](https://www.virustotal.com/gui/file/3b6b1e6d4beadf91e56f9c36f1eb5cdb318a2bb874eb3f65447751cb57e80622) (0 of 65 engines).
- Settings: `switch/horizon/horizon-graphics.txt` and `options.txt`. The setup program also writes `switch/horizon/env.txt` with the thread and shader settings this release was tuned with.
- The first start builds a shader cache next to the game (`pipeline.cache`); later starts are quick.
- If the game closes at launch, start it from the homebrew menu opened with **R** held, so it gets full application memory, and read `switch/horizon/log.txt`.
- Build instructions: [BUILDING.md](BUILDING.md).

## Credits and licences
- [Horizon](https://github.com/horizon-rust/horizon), the Rust rewrite of Minecraft: Java Edition, by Ludovic Marie and the Horizon contributors.
- The original Switch version, [Horizon NX](https://github.com/JohnUzoka/horizon-nx) and [bevy-horizon](https://github.com/JohnUzoka/bevy-horizon) by [JohnUzoka](https://github.com/JohnUzoka), and the fork this port is based on by [KoHaku743](https://github.com/KoHaku743/horizon-nx).
- [mesa-switch](https://github.com/danfromtico/mesa-switch) by danfromtico and NaGaa95, based on Mesa's NVK, which the Switch version builds on.
- [devkitPro](https://devkitpro.org) and [libnx](https://github.com/switchbrew/libnx).
- [kaiHEN](https://github.com/ouncebrew/kaihen) and the [ounce-devkit](https://github.com/ouncebrew/ounce-devkit) by ouncebrew.
- Switch 2 port, performance work and setup program by OverkillLabs.

This repository contains only the Switch 2 changes and the tools to build them, released under the LGPL 3.0 or later like the projects it is built on (`LICENSE`, third party notices in `licenses/`). Minecraft is a trademark of Mojang Synergies AB. This project is not affiliated with or endorsed by Mojang or Microsoft.
