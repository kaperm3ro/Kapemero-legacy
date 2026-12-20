fn main() {
    // Ported from VODKA (skuza-oss/vodka@1b586687, GPL-3.0-or-later):
    // Restrict static DLL imports of the launcher executable to System32
    // so mod proxy DLLs (winmm.dll, dxgi.dll, d3d12.dll, version.dll) placed
    // next to the launcher cannot hijack or crash it. Child `victory.exe`
    // processes keep the normal Windows DLL search order for mods/Agility SDK.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bin=kapemero-launcher=/DEPENDENTLOADFLAG:0x800");
    }
}
