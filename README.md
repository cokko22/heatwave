# Heatwave

Runs an Xbox Series title on a Windows PC, from files you supply. A changed version of
[larp](#credits) and [VIctory](https://github.com/Marvisak/VIctory), tuned for AMD Radeon (RDNA 2) cards.

**This repository holds no game files.** You need your own copy of the game. Heatwave is not made,
endorsed or supported by the game's developer or publisher.

![The launcher](docs/pictures/launcher.jpg)

**[Download HeatwaveSetup.exe](https://github.com/cokko22/heatwave/releases/latest/download/HeatwaveSetup.exe)**, start it, pick your game's folder, done. It gets the
newest package from this page, checks it, installs it and makes a shortcut. Start it again to update: saves,
settings and compiled shaders stay.

## What is different from the other builds

Heatwave started from larp v1.2.3-amd (gamingwithhomie) in December 2026. Some 300 changes went in since: fixes taken over from larp, VODKA, vodka-rdna, iceboerg's larp-amd and funk-larp, and work of its own. The aim is narrower than theirs: a steady picture on an 8 GB AMD card, with a Ryzen 7 5700X3D and a Radeon RX 6650 XT as the test PC.

**New in Heatwave**

- **A launcher and a setup program.** No .cmd files or .ini files to edit: profile, resolution, upscaler, frame generation and folders are picked in a window, and shaders can be compiled with the game closed.
- **XeSS frame generation**, 2x to 4x, through OptiScaler, as a choice in the launcher. OptiScaler is loaded only while it is picked or switched on by itself (its menu: Insert), so FSR 4 runs untouched otherwise.
- **An Effects page in the launcher**: depth of field, vignettes, heat haze, film grain, lens flares, chromatic aberration and motion blur, each on or off, and the strength of the bloom. Only the few shaders that have the effect are made again, not all of them.
- **Resizable BAR on Windows 10** for AMD cards. Direct3D offers it to programs only from Windows 11 24H2 on; Heatwave uses the AMD driver's own per-game way. On the test PC the card read upload memory at 75 to 100 GB/s in place of 14.
- **Shorter shaders on AMD cards.** The translator writes less code for the same result: the console's own instructions where the card has them, wave sizes as on the console, no needless loops. The changes were held against 270 of the game's real programs.
- **A short first start.** The game waits for the 8,000 or so shaders that play really uses, not for all 100,000; the rest are compiled beside it, or all at once from the launcher (about 15 minutes on the test PC).
- **Steadier frames.** The game's threads run in the console's order, waits end on time, the card's clock is kept from sinking between frames, and logs and saves are written beside the game's threads.
- **Ray tracing that does less.** A structure asked for again with the same geometry is not built again, and builds share their barriers.
- **Card memory that fits 8 GB.** Shadow maps share memory, heaps are smaller and are emptied when the card fills up, and texture detail follows the room that is left.
- **A new F9 panel** with frame times, lows, card, processor and memory, and a plainer F10 menu.

**Taken over from the other projects and on by default**

- From VODKA: the game's compute work on a queue of its own (Series S profile), command lists recorded on threads beside the game's, exact mesh shader counts, sound work beside the game's mixer, and many shader fixes (shadows, water, hair, fog, road surfaces)
- From iceboerg's larp-amd: textures moved into the card's memory without stopping the frame
- From larp: ray tracing, streaming and denoiser fixes made after v1.2.3

**Left out or different on purpose**

- Depth of field, vignettes, heat haze and the dark screen edges are off. The console has them.
- DLSS works only if you add NVIDIA's files yourself. DittoSR is not in the package.
- Windows only. NVIDIA and Intel cards are untested: on those, larp or VODKA are the safer choice.

No side-by-side speed test against the current versions of the other projects has been made, so no "x % faster" here.

## Playing

Windows 10 or 11, a processor with AVX2, 16 GB of memory, a DirectX 12 card with ray tracing and 8 GB.
It is made and tested on one card, a Radeon RX 6650 XT; others may have problems.

1. Run `HeatwaveSetup.exe`. (Windows may warn about it, since it is not signed: More info, Run anyway. Or take
   `Heatwave-windows.zip` from the [release](https://github.com/cokko22/heatwave/releases/latest) and extract it yourself.)
2. In Heatwave, under Graphics, pick Series S (8 GB or less), Series X, or PS5 Pro (12 GB or more).
3. Press Play. The first start compiles the most used shaders before the game goes on; the rest follow while you play, so the first minutes can stutter. Compile shaders in the launcher makes them all first.

More: [controls](docs/controls-and-input.md), [every switch](docs/environment-variables.md),
[questions](docs/faq.md), [troubleshooting](docs/troubleshooting-and-crashes.md). (The last two come from
larp and still speak of its own package.)

## Building

Rust (the toolchain in `rust-toolchain.toml`), Visual Studio's C++ build tools and the Windows SDK.

In Git Bash (with Python on the path):

```bash
package/build.sh                       # the program, its shaders, the launcher, the setup program
package/third-party.sh others          # AMD's, Intel's, Microsoft's and OptiScaler's files, by checksum
package/make.sh out others             # the zip and the setup program
```

GitHub does the same for every change: [the builds and their logs](https://github.com/cokko22/heatwave/actions). Releases
from the next one on are made there and carry a stamp that says which source they were built from. To check one, with
[GitHub's command line](https://cli.github.com): `gh attestation verify HeatwaveSetup.exe --repo cokko22/heatwave`

## Open source

All of Heatwave's own code is here: the program, the launcher, the setup program and the scripts that pack them. The
package also carries files of others that exist only as binaries, passed on unmodified: AMD's FSR, Intel's XeSS, and
Microsoft's Direct3D and C++ runtimes. Without FSR and XeSS the program still builds and runs, with the game's own
upscaler. `package/licenses/THIRD-PARTY.txt` lists each file.

## Credits

### Upstream Foundations
- **CNF (`larp` commit `1c2a608`, `GPL-3.0-or-later`)** — original `larp` base preserved untouched on the [`stock-original`](https://github.com/gamingwithhomie/larp/tree/stock-original) branch.
- **[VIctory](https://github.com/Marvisak/VIctory)** by Marvisak and contributors (`GPL-3.0-or-later`).
- **[Darner](https://github.com/tyr0nsur/Darner)** and contributors (`GPL-3.0-or-later`) for DualSense HID, button prompts, `nv-profile`, HDR10, exposure, AMD `amdxc64` fixes, phone audio, direct mouse camera, and Z-ROX controller hold.
- **[XCL](https://github.com/ivall/xcl)** by ivall and contributors (`GPL-2.0-only`) as behavioral reference.

### Community Contributors & Maintainers
Huge thanks to everyone whose PRs, debugging, DRED/RGD captures, and hardware testing made this fork possible:
- **Core Reviewers, GPU, Shaders, Memory & Stability:** `@vanya890`, `@ZerefDragnee1l`, `@Kal0s-design`, `@weidana678-star`, `@snakeed`, `@erdtreefaithful`, `@yyc160`, `@kadiratesdev`, `@ambrosia-works`, `@Lakanya`, `@smacket-dev`, `@prikhi`, `@SteamEngineAmur`, `@ExzoTikStyle`, `@unluckiestly`, `@mikakod`, `@az1111mb`, `@HolyRoses`, `@DriifterSelf`, `@Logan1h`, `@iws322112`, `@rtho782`, `@kirksw`, `@talfour`, `@Sans0001010`, `@owsware`, `@Bud-Open`, **Mitto** (`drawn-pipelines.txt` hot-PSO residency design).
- **AMD RDNA Debugging, Live-Quads Breakthrough & Community Forks:** `@Dyll-Dot`, `@Skilletz-ttv`, `@Spo7ty`, `@iceboerg00` (`larp-amd`), `@Bov3rs` (`larp-amd`), `@Zelbrad` (`VIda-LARP`), `@StormicK` (`larp-amd-linux`), `@MrStuffnStuff` ([`MrStuffnStuff/larp-amd-linux`](https://github.com/MrStuffnStuff/larp-amd-linux)).
- **Linux / SteamOS / Proton:** `@cadae`, `@r32601366`.
- **Controls, Input, Ultrawide, UI & Localisation:** `@greedtv92`, `@IndianStalker`, `@Kassadd`, `@860776819`, `@Logard0`, `@Lynat1k`, `@Wraithstalker90`, `@H-Bole`, `@Magn-coder`, `@SheppardX`, `@Omnicrash`, `@compl3xity1337`.
- **VODKA** and **LarpCeption** (`GPL-3.0-or-later`), from which many of the speed-ups were taken over.
- **[larpcity/larp](https://git.larpcity.xyz/larpcity/larp)** and its contributors (`GPL-3.0`): the exact shaders for the heavy passes, the RX 6000 crash fix, no freezes while a shader is compiled, mouse fixes and many smaller processor savings.
- **[vodka-rdna](https://git.gtahub.st/VGLALALA/vodka-rdna)** by VGLALALA and contributors (`GPL-3.0`) and **larp-more-better**: the PS5 Pro settings, the fixes for shadow rings at headlights, blurry streamed textures, flickering water, missing rain and texture shimmer, the ray query crash on RX 9000 cards (found by LiquidChrist and Vados2343), and XeSS 3x and 4x.
- **[OptiScaler](https://github.com/optiscaler/OptiScaler)** (`GPL-3.0`), which brings Intel's XeSS frame generation.

Licensed under **GPL-3.0-or-later**: see [LICENSE](LICENSE). Other parts: `package/licenses/THIRD-PARTY.txt`.
