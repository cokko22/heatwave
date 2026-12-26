# Starts the game with the program in this folder, in its window, and waits for it to end. Started by
# series-x.cmd (the game sees an Xbox Series X) and series-s.cmd (which passes -SeriesS); both hand on
# -Intro, which keeps the game's intro video.
#
# The game's folder is read from game-dir.txt (configure.cmd writes it), the frame-rate cap and the
# stream budget from options.ini, both in the package's folder, at each launch. The shader cache, the
# game's saves and settings, and the log stay there too: cache\, data\, logs\play.log (written anew at
# each launch).
# The other launchers (quality, timing, diag) start this same file with -Set 'NAME=value;NAME=value',
# switches on top of the ones below, and -Log, their log's name: no launcher keeps settings of its own.
param([switch]$Intro, [switch]$SeriesS, [switch]$Pro, [string]$Set = '', [string]$Log = 'play.log', [switch]$Warm, [switch]$Quick)
$ErrorActionPreference = 'Stop'
$bin = $PSScriptRoot
$here = Split-Path -Parent $bin

$gameFile = Join-Path $here 'game-dir.txt'
if (-not (Test-Path $gameFile)) { throw 'no game-dir.txt: run configure.cmd first' }
$gameDir = (Get-Content $gameFile -TotalCount 1).Trim()
$title = Join-Path $gameDir 'game_scarlett_master.exe'
if (-not (Test-Path $title)) { throw "no game at ${title}: run configure.cmd again" }

# options.ini: `key = value` lines, `;` starts a comment. A key left out keeps the value below.
$ini = Join-Path $here 'options.ini'
$opt = @{ frame_rate = '60'; stream_budget = 'default'; fsr_fg_version = 'default'; crowd_density = '1'; traffic_density = '1'; first_person_fov = 'default'; field_of_view = 'default' }
if (Test-Path $ini) {
    foreach ($line in Get-Content $ini) {
        $t = ($line -replace '[;#].*$', '').Trim()
        if (-not $t) { continue }
        $k, $v = $t -split '=', 2 | ForEach-Object { $_.Trim().ToLowerInvariant() }
        if ($null -eq $v -or -not $opt.ContainsKey($k)) { throw "${ini}: not an option: $line" }
        $opt[$k] = $v
    }
}
if ($opt['frame_rate'] -notin '30', '40', '60', '120', '240') {
    throw "${ini}: frame_rate is 30, 40 or 60, not $($opt['frame_rate'])"
}
if ($opt['stream_budget'] -notmatch '^(default|[1-9][0-9]{0,6})$') {
    throw "${ini}: stream_budget is default or a number of MB (as 2000), not $($opt['stream_budget'])"
}
if ($opt['fsr_fg_version'] -notmatch '^(default|[0-9]+(\.[0-9]+){0,2})$') {
    throw "${ini}: fsr_fg_version is default or a version (as 3.1), not $($opt['fsr_fg_version'])"
}

# Only these switches: none taken over from the shell this is started in.
Get-ChildItem env:LARP_* | ForEach-Object { Remove-Item "env:$($_.Name)" }
# heatwave.ini, the launcher's: folders kept elsewhere than in the package (cache_dir, data_dir, log_dir).
$dirs = @{ cache_dir = Join-Path $here 'cache'; data_dir = Join-Path $here 'data'; log_dir = Join-Path $here 'logs' }
$own = Join-Path $here 'heatwave.ini'
if (Test-Path -LiteralPath $own) {
    foreach ($line in Get-Content -LiteralPath $own -Encoding UTF8) {
        if ($line -match '^\s*(cache_dir|data_dir|log_dir)\s*=\s*(.+?)\s*$') {
            # Never made anew here: a drive that is not there must not start the game with empty saves.
            if (-not (Test-Path -LiteralPath $Matches[2] -PathType Container)) { throw "${own}: folder not found: $($Matches[2])" }
            $dirs[$Matches[1]] = $Matches[2]
        }
    }
}
$env:LARP_CACHE_DIR = $dirs['cache_dir']
$env:LARP_DATA_DIR = $dirs['data_dir']
$env:LARP_FRAME_RATE = $opt['frame_rate']
$env:LARP_DLSS_PATH = Join-Path $bin 'dlss'
$env:LARP_FSR_PATH = Join-Path $bin 'fsr'
$env:LARP_DS_TRIGGERS = '1'
$env:LARP_PROMPTS = 'auto'
$env:LARP_TRAINER = '1'
# Texture sharpness: the game's own (stock).
$env:LARP_MIP_BIAS = '0'
# Roads and floors seen at a shallow angle: '1' filters them at 16x (sharper ahead), '0' as the console (mostly 4x).
$env:LARP_ANISO_16 = '0'
# Saves five short samples (two frames each, ~350 MB in all, over the first 2 minutes of the world) of what FSR is given,
# to find the smearing; stays on this PC. For one run: a # in front turns it off.
# $env:LARP_UPSCALER_SAMPLES = Join-Path $here 'logs\samples'
# The world held to 30 frames a second, the menus free up to the title's cap (60).
$env:LARP_WORLD_FPS = '30'
# v1.3.0's empty-list skip off: the card hung entering the world with it on (2026-12-09).
$env:LARP_OPT_SKIP_UNTOUCHED_LISTS = '0'
# Each frame waits at most 8 ms for graphics pipelines still being compiled: fewer shader hitches
# while driving (16, 32, 64 wait longer; 0 or unset is off).
$env:LARP_PIPELINE_WAIT_MS = '8'
# One that takes longer stays out of the picture for up to this long while it is compiled beside the game, where the
# game stood still for it before (up to a second each in a tester's log). '0': as before.
$env:LARP_PIPELINE_GRACE_MS = '3000'
# Screen effects left out (ported from VODKA; one switched makes the few shaders that have it anew): on a Series S
# only. A Series X and the PS5 Pro settings keep the game's own look. The launcher's Effects page goes before these.
$effects = if ($SeriesS) { '0' } else { '1' }
$env:LARP_DEPTH_OF_FIELD = $effects
$env:LARP_VIGNETTE = $effects
$env:LARP_HEAT_HAZE = $effects
# The dark top/bottom screen gradient (dark screen edges).
$env:LARP_DARK_EDGES = $effects
# Film grain and lens flares, left out where the game builds its post-processing (no shader change):
# $env:LARP_FILM_GRAIN = '0'
# $env:LARP_LENS_FLARES = '0'
# Stuck weather fix (upstream, game build 1.0.2.1 only).
if (Test-Path -LiteralPath (Join-Path $here 'mods\VarIableWeather.dll')) { $env:LARP_WEATHER_FIX = '0' }  # (that mod drives the weather itself)
# Variable rate shading: the title's per-draw rates go to the card (needs vrs_enabled = on in settings.ini).
$env:LARP_VRS = '0'
# Textures under the upscaler: the game sharpens them by a whole level more than the picture can show, which shimmers;
# 'auto' eases that by about half a level (softer), '0' leaves it as on the console.
$env:LARP_TEXTURE_BIAS = '0'
# Discarded pixels of leaves, fences, hair and glass go on with their neighbours, as on the console: texture detail
# at their edges is right. '0': the simpler form (one long shader rebuild at the next start; no breakable-glass pass).
$env:LARP_KILLS_GO_ON = '1'
# Each shadow map has its own readable copy again: sharing one mixed up the shadows of several lights.
$env:LARP_SHARED_TWINS = '0'
# The game's own brightness shift and dark vignette while driving fast or aiming ('1' or a # in front: as the game has it).
$env:LARP_AIM_VIGNETTE = $effects
# Graphics quality: the game's own settings, nothing raised. A list here raises settings above them.
$env:LARP_PICTURE_FLOOR = ''
# PS5 Pro (series-x-pro.cmd): a Series X with these raised at least this far, for cards of 12 GB and more. An option
# set in the F10 menu goes before its value here. (The set is vodka-rdna's, from recompdev/tequila and LMB.)
# The other two profiles take them with "picture = pro" in heatwave.ini (the launcher's Graphics page): their own
# console's memory and distances, the picture of this one.
$proPicture = (Test-Path -LiteralPath $own) -and (Select-String -LiteralPath $own -Pattern '^\s*picture\s*=\s*pro\s*$' -Quiet)
if ($proPicture -and -not $Pro) { Write-Host 'picture: the PS5 Pro settings (launcher)' }
if ($Pro -or $proPicture) {
    $env:LARP_PICTURE_FLOOR = (
        'bvh_quality=ultra,rt_directional_shadows=low,rt_lod_light_shadows=on,rt_dynamic_shadows=on,' +
        'global_illumination_quality=high,reflection_quality=high,mirror_quality=high,' +
        'directional_shadow_quality=high,local_shadow_quality=high,shadow_soft_shadows=high,' +
        'directional_screen_space_shadow_quality=2,lighting_quality=high,particle_quality=high,' +
        'subsurface_scatter_quality=high,tessellation=high,texture_quality=high,volumetrics_quality=medium,' +
        'water_quality=high,async_compute_enabled=on,damage_models_enabled=on,decal_quality=high,' +
        'decoration_resolution_shift=0,deepsurface_quality=high,fur_display_quality=high,' +
        'hair_gpu_memory_budget=high,hair_simulation_quality=high,texture_streaming_quality=medium,' +
        'ped_max_texture_quality=high,ped_prop_max_texture_quality=high,pom_quality=high,' +
        'shadow_alpha_shadow_quality=high,shadow_alpha_tinted_shadows=on,shadow_grass_shadows=high,' +
        'shadow_long_shadows=on,shadow_particle_shadows=on,vehicle_max_texture_quality=ultra,vehicle_hd_count=2,' +
        'volumetrics_lighting_quality=medium,volumetrics_raymarch_resolution_unclamped=on,' +
        'water_lighting_quality=high,water_simulation_quality=high,water_surface_wave_sim_quality=high,' +
        'weapon_max_texture_quality=medium,map_msaa=on,timecycle_quality=medium')
}
if ($opt['fsr_fg_version'] -ne 'default') { $env:LARP_FSR_FG_VERSION = $opt['fsr_fg_version'] }
# Crowd / traffic density, 0 to 1.5 (1 = the game's own; lower = fewer peds and cars, less CPU).
$env:LARP_CROWD_DENSITY = $opt['crowd_density']
$env:LARP_TRAFFIC_DENSITY = $opt['traffic_density']
# First-person FOV, horizontal degrees at 16:9 (70 to 120); default = the game's own.
if ($opt['first_person_fov'] -ne 'default') { $env:LARP_FIRST_PERSON_FOV = $opt['first_person_fov'] }
# The same for every other view.
if ($opt['field_of_view'] -ne 'default') { $env:LARP_FOV = $opt['field_of_view'] }
# Optional: uncomment to enable MFGUnlocker (DLSS FG on RTX 30-series) or HDR10 output:
# Wake job workers when the main thread waits on a task graph (iceboerg; aims at 20-40 ms frame spikes): '1', 'all' or 'report'.
# $env:LARP_JOIN_WAKE = '1'
# Run the game's queue submissions on a layer thread (vodka; experimental).
# $env:LARP_SUBMIT_AHEAD = '1'
$env:LARP_DEFER_LISTS = '1'  # the game's recording threads only write their calls down; larp-list threads do our part beside them ('0' off)
# $env:LARP_GPU_DETILE = '1'       # VODKA: big streamed BC mips detiled on the card instead of CPU workers
$env:LARP_SCRATCH_ON_CARD = '1'  # list scratch in VRAM, copied up per list (no GPU upload heap on Windows 10)
$env:LARP_EVEN_PACING = '1'  # frames never start early to catch up: steadier frame-to-frame times
# $env:LARP_VRAM_DEFRAG = '0'  # sky-squares check (2026-12-17 run had it off; VRAM went 0.2-0.8 GB past budget): '0' turns the VRAM defragmentation off
# The driver compiles again in the background for minutes after a start: on two processors, not on all.
$env:LARP_BACKGROUND_QUIET = '1'
# Still to be measured on the test PC: the game's recording threads first in line; a core each for the frame's threads.
# $env:LARP_OPT_RECORD_PRIORITY = '1'
# $env:LARP_CORES = 'pairs'
$env:LARP_STAND_STACKS = '0'  # never stop every thread to look at a long call: that froze the game for 3.8 s (2026-12-24)
# (measuring run only: it takes time from frames that are late already) $env:LARP_CARD_SAMPLES = 'dips'  # where the card's time goes, measured only while frames run late (for the log)
$env:LARP_CLOCK_KEEPER = 'always'  # the card's clock held up at all times (the 37th build's gaps-only way let it sag)
$env:LARP_REBAR = '1'  # small data every shader reads lies in the card's memory, written by the processor (Resizable BAR, by AMD's per-game way); '0' off
if (-not $SeriesS) {  # shadow maps drawn the way the game itself can: less memory on the card; '0' off, in user.ps1
    $env:LARP_SHADOW_BY_DRAWING = '1'
    $env:LARP_LAZY_DEPTH_TWIN = '1'
}
# $env:LARP_SUBMIT_PROFILE = (Join-Path (Split-Path $bin) 'logs\submit-samples.bin')  # twenty seconds in sixty: what the submitting thread runs
# $env:LARP_CARD_TIMES = '1'  # measurement run: GPU time by program and the layer's waits, in the log
# Exact mesh-shader counts are on by default; '0' goes back to the declared maxima.
# $env:LARP_MESH_EXACT = '0'
# $env:LARP_MFG_UNLOCKER = '1'
# $env:LARP_HDR = '1'
# user.ps1 next to options.ini: the user's own switches (as LARP_OWNED, the add-on Store IDs owned),
# run after the ones above so they are not wiped.
$userPs1 = Join-Path $here 'user.ps1'
if (Test-Path -LiteralPath $userPs1) { . $userPs1 }
foreach ($pair in ($Set -split ';' | Where-Object { $_.Trim() })) {
    $k, $v = $pair -split '=', 2 | ForEach-Object { $_.Trim() }
    Set-Item -Path "env:$k" -Value $v
    Write-Host "set:  $k=$v"
}

# The launcher's picks (heatwave.ini) go before the .cmd's own -Set switches.
$generator = ''; $rate = '2x'; $menu = $false
if (Test-Path -LiteralPath $own) {
    $picks = @{ upscaler = 'LARP_UPSCALER'; upscaler_quality = 'LARP_UPSCALER_SCALE'; sharpening = 'LARP_SHARPENING'; world_fps = 'LARP_WORLD_FPS'; fsr_version = 'LARP_FSR_VERSION'; frame_generation = ''; frame_generation_rate = '' }
    # The Effects page: which of the program's switches each row is. (The vignette and the dark edges go together: the
    # program leaves both out for either.)
    $shown = @{ depth_of_field = @('LARP_DEPTH_OF_FIELD'); vignette = @('LARP_VIGNETTE', 'LARP_DARK_EDGES'); aim_vignette = @('LARP_AIM_VIGNETTE')
        heat_haze = @('LARP_HEAT_HAZE'); film_grain = @('LARP_FILM_GRAIN'); lens_flares = @('LARP_LENS_FLARES'); chromatic_aberration = @('LARP_CHROMATIC_ABERRATION') }
    foreach ($line in Get-Content -LiteralPath $own -Encoding UTF8) {
        if ($line -match '^\s*optiscaler\s*=\s*on\s*$') { $menu = $true; continue }
        if ($line -match '^\s*bloom\s*=\s*([\d.]+)\s*$') { $env:LARP_BLOOM = $Matches[1]; Write-Host "effect: bloom times $($Matches[1]) (launcher)"; continue }
        if ($line -match '^\s*effect_(\w+)\s*=\s*(on|off)\s*$' -and $shown[$Matches[1]]) {
            foreach ($name in $shown[$Matches[1]]) { Set-Item -Path "env:$name" -Value $(if ($Matches[2] -eq 'on') { '1' } else { '0' }) }
            Write-Host "effect: $($Matches[1].Replace('_', ' ')) $($Matches[2]) (launcher)"
            continue
        }
        if ($line -match '^\s*(upscaler|upscaler_quality|sharpening|world_fps|fsr_version|frame_generation|frame_generation_rate)\s*=\s*(.+?)\s*$') {
            if ($Matches[1] -eq 'frame_generation') { $generator = $Matches[2].ToLowerInvariant(); continue }
            if ($Matches[1] -eq 'frame_generation_rate') { $rate = $Matches[2]; continue }
            Set-Item -Path "env:$($picks[$Matches[1]])" -Value $Matches[2]
            Write-Host "set:  $($picks[$Matches[1]])=$($Matches[2]) (launcher)"
        }
    }
}

# -Warm (the launcher's button): only the shaders are compiled, the game closed, and the program leaves by itself.
if ($Warm) {
    $Log = 'play-warmup.log'
    # The list of what the game makes comes with the package (no shader is in it); the program adds what the player's
    # own list lacks, and takes the shaders it names from the game's own files.
    $lists = Join-Path $dirs['cache_dir'] 'pipelines'
    $packed = Join-Path $bin 'used\created-pipelines.bin.gz'
    if (Test-Path -LiteralPath $packed) {
        New-Item -ItemType Directory -Force $lists | Out-Null
        $list = Join-Path $lists 'shipped-pipelines.bin'
        $in = New-Object IO.Compression.GZipStream ([IO.File]::OpenRead($packed)), ([IO.Compression.CompressionMode]::Decompress)
        $to = [IO.File]::Create("$list.new")
        try { $in.CopyTo($to) } finally { $to.Dispose(); $in.Dispose() }
        Move-Item -LiteralPath "$list.new" $list -Force
        foreach ($f in 'drawn-pipelines.txt', 'dispatched-pipelines.txt', 'quad-pipelines.txt') {
            $mine = Join-Path $lists $f
            $have = New-Object 'Collections.Generic.HashSet[string]'
            if (Test-Path -LiteralPath $mine) { foreach ($l in [IO.File]::ReadAllLines($mine)) { [void]$have.Add($l.Trim()) } }
            $more = @([IO.File]::ReadAllLines((Join-Path $bin "used\$f")) | Where-Object { $_.Trim() -and $have.Add($_.Trim()) })
            if ($more) { [IO.File]::AppendAllText($mine, "`n" + ($more -join "`n") + "`n") }
        }
    }
}

# Frame generation: off, fsr, dlss, mvfg (the program's own ones) or xess (Intel's, through OptiScaler).
$xess = $generator -eq 'xess' -and -not $Warm
if ($xess -and $env:LARP_UPSCALER -ne 'fsr') { Write-Host 'XeSS frame generation needs the FSR upscaler: left off'; $xess = $false }
if ($generator -in 'fsr', 'dlss', 'mvfg') {
    $env:LARP_FRAME_GENERATION = if ($generator -eq 'fsr') { '2x' } else { $rate }
    $env:LARP_FRAME_GENERATOR = $generator
}
elseif ($generator) { $env:LARP_FRAME_GENERATION = 'off' }

# OptiScaler takes FSR over as soon as Windows finds it beside the program, so it lies in bin\optiscaler and is put
# there (as dxgi.dll) only for a run with XeSS frame generation, or with OptiScaler switched on in the launcher (its
# menu, on Insert). dxgi.heatwave says that this script put it there: any other dxgi.dll is the user's, and stays.
$opti = Join-Path $bin 'optiscaler'
$beside = Join-Path $bin 'dxgi.dll'
$mine = Join-Path $opti 'OptiScaler.dll'
$note = Join-Path $bin 'dxgi.heatwave'
$menu = $menu -and -not $Warm
$same = (Test-Path -LiteralPath $beside) -and (Test-Path -LiteralPath $mine) -and (Get-FileHash -LiteralPath $beside).Hash -eq (Get-FileHash -LiteralPath $mine).Hash
$ours = $same -and (Test-Path -LiteralPath $note)
# (The first release kept no such note; its OptiScaler.ini tells.)
if ($same -and -not $ours) {
    $was = Join-Path $bin 'OptiScaler.ini'
    $ours = (Test-Path -LiteralPath $was) -and (Select-String -LiteralPath $was -Pattern '^FGOutput *= *xefg' -Quiet) -and -not (Select-String -LiteralPath $was -SimpleMatch '; Heatwave settings 2' -Quiet)
}
$last = if (Test-Path -LiteralPath $note) { [IO.File]::ReadAllText($note).Trim() } else { '' }
if (($xess -or $menu) -and -not (Test-Path -LiteralPath $mine)) { throw "OptiScaler is picked, but $opti is not complete" }
if ($xess -or $menu) {
    if ((Test-Path -LiteralPath $beside) -and -not $same) { throw "${beside} is another program's: OptiScaler cannot start beside it" }
    # The first release's file held the test PC's own tuning (a sharpening pass, the RX 6000's FSR 4 model): it is
    # replaced once, and kept as OptiScaler.old.ini. After that the file holds the user's choices.
    $before = Join-Path $bin 'OptiScaler.ini'
    if ((Test-Path -LiteralPath $before) -and -not (Select-String -LiteralPath $before -SimpleMatch '; Heatwave settings 2' -Quiet)) {
        Move-Item -LiteralPath $before (Join-Path $bin 'OptiScaler.old.ini') -Force
    }
    foreach ($f in 'libxess.dll', 'libxess_fg.dll', 'libxell.dll', 'fakenvapi.dll', 'fakenvapi.ini', 'OptiScaler.ini') {
        $to = Join-Path $bin $f
        # (After an update the libraries are new ones; an .ini holds the user's own choices.)
        $new = -not (Test-Path -LiteralPath $to) -or ($f -like '*.dll' -and (Get-Item -LiteralPath $to).Length -ne (Get-Item -LiteralPath (Join-Path $opti $f)).Length)
        if ($new) { Copy-Item -LiteralPath (Join-Path $opti $f) $to -Force }
    }
    if (-not $same) { Copy-Item -LiteralPath $mine $beside -Force; $ours = $true }
    if ($ours) { [IO.File]::WriteAllText($note, $(if ($xess) { 'xess' } else { 'menu' })) }
    # Its own menu's other choices stay; these are the ones the launcher decides.
    $latin = [Text.Encoding]::GetEncoding(28591)
    $optiIni = Join-Path $bin 'OptiScaler.ini'
    $text = [IO.File]::ReadAllText($optiIni, $latin)
    $four = if ($env:LARP_FSR_VERSION -and $env:LARP_FSR_VERSION -notlike '4*') { 'false' } else { 'auto' }
    $write = @(@('Inputs', 'EnableFfxInputs', 'true'), @('Inputs', 'UseFfxInputs', 'true'), @('FSR', 'Fsr4Update', $four))
    # Frames made between two of the game's; the program lifts Intel's limit of one on other makers' cards.
    if ($xess) {
        $between = @{ '3x' = '2'; '4x' = '3' }[$rate]
        if ($between) { $env:LARP_XESS_FG_FRAMES = $between } else { $between = '1' }
        $write += @('XeFG', 'InterpolationCount', $between), @('FrameGen', 'Enabled', 'true'), @('FrameGen', 'FGInput', 'upscaler'), @('FrameGen', 'FGOutput', 'xefg')
    }
    # (Frame generation that this script switched on goes off again; what the user picks in OptiScaler's menu stays.)
    elseif ($last -ne 'menu') { $write += @('FrameGen', 'Enabled', 'false'), @('FrameGen', 'FGInput', 'nofg'), @('FrameGen', 'FGOutput', 'nofg') }
    # An RX 9000 runs FSR 4 in full precision (FP8); the packed-integer model picked in this file is the RX 6000's.
    $card = (Get-CimInstance Win32_VideoController -ErrorAction SilentlyContinue).Name -join ';'
    if ($card -match 'RX 90\d\d') { $text = [regex]::Replace($text, '(?m)^(Fsr4ForceEnableInt8 *= *)2\b', '${1}auto') }
    foreach ($s in $write) {
        $text = [regex]::Replace($text, "(?ms)(^\[$($s[0])\](?:(?!^\[).)*?^$($s[1]) *= *)[^\r\n]*", ('${1}' + $s[2]))
    }
    [IO.File]::WriteAllText($optiIni, $text, $latin)
    Write-Host 'OptiScaler: loaded, its menu opens with the Insert key in the game'
    if ($xess) {
        $env:LARP_FRAME_GENERATION = 'off'
        Write-Host "frame generation: XeSS (OptiScaler), $([int]$between + 1)x"
    }
}
elseif ($ours) { Remove-Item -LiteralPath $beside, $note -ErrorAction SilentlyContinue }

# -Quick (the launcher's, while not every shader was made yet): the game waits only for the shaders that play has
# really used so far, by the lists in bin\used (hashes only); the rest are made beside it.
$known = Join-Path $dirs['cache_dir'] 'pipelines'
if ($Quick -and -not $Warm) {
    if (-not (Test-Path -LiteralPath (Join-Path $known 'drawn-pipelines.txt'))) {
        New-Item -ItemType Directory -Force $known | Out-Null
        foreach ($f in 'drawn-pipelines.txt', 'dispatched-pipelines.txt', 'quad-pipelines.txt') {
            $from = Join-Path (Join-Path $bin 'used') $f
            if ((Test-Path -LiteralPath $from) -and -not (Test-Path -LiteralPath (Join-Path $known $f))) { Copy-Item -LiteralPath $from $known }
        }
    }
    $env:LARP_HOLD_SHORT = '1'
}

$logs = $dirs['log_dir']
New-Item -ItemType Directory -Force $env:LARP_CACHE_DIR, $env:LARP_DATA_DIR, $logs | Out-Null
$logFile = Join-Path $logs $Log
$log = $logFile
# After a run in which the card failed, the next one keeps a record of the card's commands, so that its log names
# the one it stopped at if it happens again (a little slower); any other run goes without.
if ((Test-Path -LiteralPath $log) -and (Select-String -LiteralPath $log -SimpleMatch 'host GPU failure' -Quiet)) { $env:LARP_D3D12_DRED = '1' }
Set-Location $here
$args_ = @('run', "`"$title`"", '--execute')
if ($SeriesS) { $args_ += @('--console', 'series-s') }
if ($opt['stream_budget'] -ne 'default') { $args_ += @('--stream-budget', $opt['stream_budget']) }
$args_ += '--'
if (-not $Intro) { $args_ += '-skipToIIS' }
Write-Host "game: $title, as an Xbox Series $(if ($SeriesS) { 'S' } else { 'X' })$(if ($Pro) { ', PS5 Pro settings' })"
Write-Host "options.ini: $($opt['frame_rate']) frames a second, stream budget $($opt['stream_budget']), FSR frame generation version $($opt['fsr_fg_version'])"
Write-Host "log:  $log"
# LARP_EXE (from -Set): another build of the program, a path under bin.
$exe = Join-Path $bin $(if ($env:LARP_EXE) { $env:LARP_EXE } else { 'larp.exe' })
# -Warm compiles with the game closed. (A build without that command runs the game until all is loaded.)
if ($Warm) {
    if ((& $exe --help | Out-String) -match '(?m)^\s+compile\s') { $args_ = @('compile', "`"$title`"") }
    else { $env:LARP_PRELOAD = '1'; $env:LARP_DISPLAY_MODE = 'borderless' }
}
$p = Start-Process -FilePath $exe -ArgumentList $args_ -NoNewWindow -PassThru `
    -RedirectStandardOutput $log -RedirectStandardError "$log.err"
$null = $p.Handle
$p.WaitForExit()
Get-Content "$log.err" | Add-Content $log
Remove-Item -LiteralPath "$log.err"
Write-Host "exit $($p.ExitCode)"
exit $p.ExitCode
