use std::path::PathBuf;

fn main() {
    let font = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest directory"))
        .join("leland_font")
        .join("Leland.otf");
    println!("cargo:rerun-if-changed={}", font.display());
    println!("cargo:rustc-env=LELAND_FONT_PATH={}", font.display());
}
