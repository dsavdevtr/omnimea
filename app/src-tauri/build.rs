fn main() {
    // Building against unpacked system packages instead of installed ones (a machine without
    // root, see docs/building.md): the final link must find their libraries' own dependencies there.
    // Only the binary gets the flag, so dependencies keep their build hashes and are not rebuilt.
    println!("cargo:rerun-if-env-changed=SB_SYSROOT");
    if let Ok(root) = std::env::var("SB_SYSROOT") {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath-link,{root}/usr/lib/x86_64-linux-gnu");
    }
    tauri_build::build()
}
