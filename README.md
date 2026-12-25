# Heatwave

Runs an Xbox Series title on a Windows PC, from files you supply. A changed version of
[larp](#credits) and [VIctory](https://github.com/Marvisak/VIctory), tuned for AMD Radeon (RDNA 2) cards.

**This repository holds no game files.** You need your own copy of the game. Heatwave is not made,
endorsed or supported by the game's developer or publisher.

![The launcher](docs/pictures/launcher.jpg)

**[Download HeatwaveSetup.exe](https://github.com/cokko22/heatwave/releases/latest/download/HeatwaveSetup.exe)**, start it, pick your game's folder, done. It gets the
newest package from this page, checks it, installs it and makes a shortcut. Start it again to update: saves,
settings and compiled shaders stay.

## What it adds

- A launcher (`launcher/`): graphics profile, resolution, upscaler, frame generation, folders, and a button that compiles the shaders ahead
- Frame generation: XeSS (through OptiScaler), FSR, MVFG, and DLSS where its files are present
- A performance panel (F9) and a settings menu (F10)
- Resizable BAR on AMD cards under Windows 10, by the driver's own per-game setting
- Less processor and card work in each frame, and a steadier pace

## Playing

Windows 10 or 11, a processor with AVX2, 16 GB of memory, a DirectX 12 card with ray tracing and 8 GB.
It is made and tested on one card, a Radeon RX 6650 XT; others may have problems.

1. Run `HeatwaveSetup.exe`. (Windows may warn about it, since it is not signed: More info, Run anyway. Or take
   `Heatwave-windows.zip` from the [release](https://github.com/cokko22/heatwave/releases/latest) and extract it yourself.)
2. In Heatwave, under Graphics, pick Series S (8 GB or less) or Series X.
3. Press Play. The first start compiles the shaders, about 15 minutes, with a counter at the top of the window.

More: [controls](docs/controls-and-input.md), [every switch](docs/environment-variables.md),
[questions](docs/faq.md), [troubleshooting](docs/troubleshooting-and-crashes.md). (The last two come from
larp and still speak of its own package.)

## Building

Rust (the toolchain in `rust-toolchain.toml`), Visual Studio's C++ build tools and the Windows SDK.

```powershell
.\build-play.cmd
.\launcher\build.cmd
.\setup\build.cmd
```

`package/make.sh` puts the package together.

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
- **[OptiScaler](https://github.com/optiscaler/OptiScaler)** (`GPL-3.0`), which brings Intel's XeSS frame generation.

Licensed under **GPL-3.0-or-later**: see [LICENSE](LICENSE). Other parts: `package/licenses/THIRD-PARTY.txt`.
