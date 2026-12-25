#![no_std]
#[repr(transparent)] pub struct P(*const u8); unsafe impl Sync for P {}
#[unsafe(no_mangle)] #[used] pub static D3D12SDKVersion: u32 = 620;
#[unsafe(no_mangle)] #[used] pub static D3D12SDKPath: P = P(c".\\D3D12\\".as_ptr().cast());
