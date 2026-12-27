//! Gives Tern.exe its icon and version. Other systems keep these beside the program (scripts/bundle.sh).

#[cfg(windows)]
fn main() {
    println!("cargo:rerun-if-changed=assets/windows.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    let version = env!("CARGO_PKG_VERSION");
    let macros = [format!("VERSION=\"{version}\""), format!("VERSION_NUMBERS={},0", version.replace('.', ","))];
    embed_resource::compile("assets/windows.rc", &macros).manifest_optional().expect("the icon and version of Tern.exe");
}

#[cfg(not(windows))]
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
}
