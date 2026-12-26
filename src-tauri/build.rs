fn main() {
    // generate_context! встраивает значки и Info.plist, но за ними не следит
    println!("cargo:rerun-if-changed=icons");
    println!("cargo:rerun-if-changed=Info.plist");
    tauri_build::build()
}
