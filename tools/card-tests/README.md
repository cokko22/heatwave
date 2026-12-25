# Tests on the card

Windows 10's own Direct3D has shader model 6.5, so test programs find no device for 6.6 and seven
`larp-shader` tests fail with "no SM 6.6 device". With the Agility SDK runtime they run (Git Bash,
from the repository's root):

    rustc --edition 2024 --crate-type=lib --emit=obj -C panic=abort -o target/ag.obj tools/card-tests/agility.rs
    export RUSTFLAGS="-C link-arg=$(cygpath -m $PWD/target/ag.obj) -C link-arg=/EXPORT:D3D12SDKVersion,DATA -C link-arg=/EXPORT:D3D12SDKPath,DATA"
    cargo test --offline --release --target-dir target/agtest -p larp-gpu -p larp-shader --lib --no-run
    # D3D12\ of the package (D3D12Core.dll, d3d12SDKLayers.dll) goes beside the test programs, in target/agtest/release/deps

- `every_live_quad_program_is_made_on_the_card`, `listed_pipelines_are_made_on_the_card` (`LARP_MAKE_HASHES`):
  the title's own pipelines made outside the game (`LARP_LIST_BENCH_DIR`: `cache\pipelines`).
- `fill_a_runs_cache` (`LARP_WARM_CACHE`: `cache`; with the switches `launch_env.py` prints): what the next
  start's loading screen would make after a change of the translator.
