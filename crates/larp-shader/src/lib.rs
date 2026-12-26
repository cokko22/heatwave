//! Xbox Series shaders to host shaders.
//!
//! An Xbox Series shader is a standard DXBC container ([`dxbc`]). Its `DXIL`
//! part ([`dxil`]) may carry Xbox additions around the LLVM bitcode: an
//! `XDAT` table before it indexing blobs after it, among them `xbop`
//! (compiler options) and the zlib-compressed GFX10 code. The bitcode may use
//! console-only intrinsics, so the GFX10 code is translated in general.

pub mod bvh;
pub mod dxbc;
pub mod dxil;
pub mod emit;
pub mod gfx10;
pub mod io;
pub mod ir;
pub mod native;
pub mod resource;
pub mod spill;
pub mod structure;

pub use dxbc::{Container, FourCC, Part};
pub use dxil::{DxilProgram, ShaderKind, XboxExtras};
pub use native::{
    HwStage, NativeProgram, ResourceType, RootParam, RootType, UsedResource, native_programs,
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ShaderError {
    #[error("not a DXBC container")]
    NotDxbc,
    #[error("malformed shader: {0}")]
    Malformed(&'static str),
    #[error("GFX10 code at {offset:#x}: {reason}")]
    Isa { offset: usize, reason: &'static str },
    /// Valid code the translator cannot handle yet: an opcode name or a construct.
    #[error("GFX10 code at {offset:#x}: {what} is not supported")]
    Unsupported { offset: usize, what: &'static str },
}

/// The translator's own sources, by which translations kept on disk tell
/// whether this translator made them (`larp-gpu` `shader_cache`): a
/// rebuild that changed no file here keeps them (the fork larp-amd,
/// 4436f8f1). Every source file of the crate but the data files of the
/// rules by hash (`emit/by_hash/*.rs` and `emit/sites/table.rs`, the
/// tables read by the code of `emit::by_hash` and `emit::sites`): each
/// translation is kept by what of them applies to its program instead
/// ([`emit::rules_for`]).
pub fn sources() -> &'static [&'static str] {
    &[
        include_str!("bvh.rs"),
        include_str!("dxbc.rs"),
        include_str!("dxil.rs"),
        include_str!("emit/alike.rs"),
        include_str!("emit/bitcode.rs"),
        include_str!("emit/bitcode/opt.rs"),
        include_str!("emit/bitcode/pairs.rs"),
        include_str!("emit/buffer_tests.rs"),
        include_str!("emit/by_hash.rs"),
        include_str!("emit/container.rs"),
        include_str!("emit/counted.rs"),
        include_str!("emit/halves.rs"),
        include_str!("emit/host.rs"),
        include_str!("emit/intersect.rs"),
        include_str!("emit/lower.rs"),
        include_str!("emit/lower/perm.rs"),
        include_str!("emit/made.rs"),
        include_str!("emit/mod.rs"),
        include_str!("emit/own_bits.rs"),
        include_str!("emit/postfx.rs"),
        include_str!("emit/rect.rs"),
        include_str!("emit/rayquery.rs"),
        include_str!("emit/sampler.rs"),
        include_str!("emit/shader.rs"),
        include_str!("emit/sites.rs"),
        include_str!("emit/threading.rs"),
        include_str!("emit/validator.rs"),
        include_str!("emit/wave.rs"),
        include_str!("gfx10/fields.rs"),
        include_str!("gfx10/mod.rs"),
        include_str!("gfx10/opcodes.rs"),
        include_str!("gfx10/sp3.rs"),
        include_str!("io.rs"),
        include_str!("ir.rs"),
        include_str!("lib.rs"),
        include_str!("native.rs"),
        include_str!("resource.rs"),
        include_str!("spill.rs"),
        include_str!("structure.rs"),
    ]
}

/// The switches the translation of a shader reads (`LARP_...`): part of
/// what a kept translation was made with. (Not the screen effects', `emit::postfx`: they change a
/// few programs, whose own keys say so, [`emit::rules_for`]; one switched does not make every shader anew.)
pub const SWITCHES: &[&str] = &[
    "LARP_BRANCH_HINTS",
    "LARP_BVH_FENCES",
    "LARP_CARD_HALVES",
    "LARP_COHERENT_VIEWS",
    "LARP_DEFER_DISCARDS",
    "LARP_HEAP_NONUNIFORM",
    "LARP_HEAP_ALIKE",
    "LARP_HEAP_FIRST_LANE",
    "LARP_HELPER_WAVES",
    "LARP_IMAGE_INT_LOAD",
    "LARP_HOIST_TABLES",
    "LARP_NATIVE_HALVES",
    "LARP_SHORT_INDEXES",
    "LARP_HALF_SAMPLES",
    "LARP_TABLE_DIRECT",
    "LARP_ROW_GROUPS",
    "LARP_SIFT_MASKS",
    "LARP_PLACE_VALUES",
    "LARP_UNTEST_PRODUCTS",
    "LARP_WHOLE_LOOPS",
    "LARP_DEAD_WAVES_LEAVE",
    "LARP_LDS_BASE",
    "LARP_HOST_WAVE",
    "LARP_JOIN_EDGES",
    "LARP_KILLS_GO_ON",
    "LARP_LEGACY_MUL_EXACT",
    "LARP_LEGACY_HELD",
    "LARP_CUBE_DIRECT",
    "LARP_PICK_LATE",
    "LARP_CARD_FIRST_LANE",
    "LARP_CARD_FRACT",
    "LARP_CONSOLE_WAVES",
    "LARP_CARD_HALF_SUM",
    "LARP_MESH_FUSED",
    "LARP_LOOP_EXIT",
    "LARP_LOOP_REPORT",
    "LARP_MESH_EDGE_FLAGS",
    "LARP_MESH_EXACT",
    "LARP_MESH_ONCE",
    "LARP_SHADER_LOOP_LIMIT",
    "LARP_SHADER_OPT",
    "LARP_UNIFORM_FIRST_LANE",
];

/// The tests' program asks for the D3D12 in `D3D12` folder beside it, as `larp.exe` does (`agility.rs`): Windows 10's
/// own is too old for the tests that need a device. Without that folder they get Windows' own.
#[cfg(test)]
mod agility_for_tests {
    #[repr(transparent)]
    pub struct Path(*const u8);
    // SAFETY: it points to a constant.
    unsafe impl Sync for Path {}
    #[unsafe(no_mangle)]
    #[used]
    pub static D3D12SDKVersion: u32 = 620;
    #[unsafe(no_mangle)]
    #[used]
    pub static D3D12SDKPath: Path = Path(c".\\D3D12\\".as_ptr().cast());
    #[unsafe(link_section = ".drectve")]
    #[used]
    static EXPORTS: [u8; 57] = *b" /EXPORT:D3D12SDKVersion,DATA /EXPORT:D3D12SDKPath,DATA  ";
}
