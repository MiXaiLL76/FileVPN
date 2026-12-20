use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=docs/assets/filevpn.ico");
    println!("cargo:rerun-if-changed=docs/assets/filevpn.rc");

    let target = env::var("TARGET").expect("Cargo sets TARGET");
    if target != "x86_64-pc-windows-gnu" {
        return;
    }

    let resource =
        PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR")).join("filevpn-icon.o");
    let windres = if env::var("HOST").as_deref() == Ok(target.as_str()) {
        "windres"
    } else {
        "x86_64-w64-mingw32-windres"
    };
    let status = Command::new(windres)
        .args(["-i", "docs/assets/filevpn.rc", "-O", "coff", "-o"])
        .arg(&resource)
        .status()
        .unwrap_or_else(|error| panic!("could not run {windres}: {error}"));
    assert!(
        status.success(),
        "{windres} failed to compile the FileVPN icon"
    );

    println!("cargo:rustc-link-arg-bin=filevpn={}", resource.display());
}
