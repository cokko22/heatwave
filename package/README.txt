HEATWAVE
========
Runs an Xbox Series title on a Windows PC from files you supply.
This package holds NO game files: you need your own copy of the game.
It is not made, endorsed or supported by the game's developer or publisher.

WHAT YOU NEED
- Windows 10 or 11, 64 bit
- A processor with AVX2 (nearly every one since 2015) and 16 GB of memory or more
- A DirectX 12 card with ray tracing and 8 GB. Made and tested on an AMD Radeon
  RX 6650 XT; other cards may have problems.

FIRST START
1. Extract the zip anywhere but inside the game's folder.
2. Start Heatwave.exe. Under File locations, pick the game's folder.
3. Under Graphics, pick Series S (8 GB or less), Series X (more), or PS5 Pro (12 GB
   or more).
4. Press Play. The first start compiles the most used shaders, with a counter at the
   top of the window. The rest follow while you play, so the first minutes can stutter.
   Compile shaders, in Heatwave, makes them all before (about 15 minutes).

IN THE GAME
F9  performance panel        F10  settings menu        F7  first person
Keys are changed on the Keybinds page of Heatwave.

SCREEN EFFECTS (Effects page)
Depth of field, vignettes, heat haze, film grain, lens flares, chromatic aberration and
motion blur, each on or off, and how strong the bloom is. Series S starts without the first ones, Series X and PS5 Pro with all of them.

FRAME GENERATION (Graphics page)
- XeSS  Intel's, through OptiScaler. 2x to 4x. Needs the FSR upscaler. Runs on any
        recent card and takes about 300 MB more of the card's memory.
        OptiScaler is loaded while this is picked, or when it is switched on by itself
        in the launcher. Its menu opens with the Insert key.
- FSR   AMD's. 2x.
- MVFG  Heatwave's own, for any card. 2x to 4x.
- DLSS  NVIDIA's own files are not in this package. If you have them, put
        nvngx_dlss.dll and nvngx_dlssg.dll in bin\dlss and it can be picked.

YOUR SAVES are in data\. Do not delete that folder.

LICENCE
Heatwave is free software, GPL-3.0-or-later (licenses\Heatwave-GPL-3.0.txt). It is
based on VIctory, larp, VODKA and LarpCeption. The source of each version is at
https://github.com/cokko22/heatwave (its release, "Source code"). The other
programs' licences are in licenses\, and
licenses\THIRD-PARTY.txt says what each file is.
