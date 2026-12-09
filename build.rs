// Puts app.ico into the exe as a Windows resource, so Explorer and the taskbar
// show the launcher icon. Uses windres from mingw. A build without windres still
// works, but then the exe keeps the default icon.
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=app.ico");
    println!("cargo:rerun-if-changed=resource.rc");

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let object = out_dir.join("app_icon.o");

    let windres = ["windres", "x86_64-w64-mingw32-windres"]
        .iter()
        .find(|tool| Command::new(tool).arg("--version").output().is_ok());

    let Some(tool) = windres else {
        println!("cargo:warning=windres not found: the exe keeps the default icon");
        return;
    };

    let status = Command::new(tool)
        .args(["-O", "coff", "-i", "resource.rc", "-o"])
        .arg(&object)
        .status();

    match status {
        Ok(status) if status.success() => {
            println!("cargo:rustc-link-arg-bins={}", object.display());
        }
        _ => println!("cargo:warning=windres failed: the exe keeps the default icon"),
    }
}
