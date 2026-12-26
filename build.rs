// Embed app.manifest into the executable (common controls v6 + Windows 10/11
// compatibility, needed for dark title bars via DWM).
fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("app.manifest");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
        manifest.display()
    );
}
