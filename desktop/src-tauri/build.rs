use std::path::{Path, PathBuf};

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let ui_dist = manifest_dir.join("../ui/dist");
    if !ui_dist.exists() {
        let _ = std::fs::create_dir_all(&ui_dist);
    }
    let placeholder_html = ui_dist.join("index.html");
    if !placeholder_html.exists() {
        let _ = std::fs::write(
            &placeholder_html,
            "<!doctype html><html><body>Pixel Mirror UI pending build</body></html>",
        );
    }

    copy_adb_dlls_to_target(&manifest_dir);
    println!("cargo:rerun-if-changed=binaries");
    println!("cargo:rerun-if-changed=resources");
    println!("cargo:rerun-if-changed=nsis");
    println!("cargo:rerun-if-changed=wix");
    tauri_build::build();
}

fn copy_adb_dlls_to_target(manifest_dir: &Path) {
    let Ok(out_dir) = std::env::var("OUT_DIR") else {
        return;
    };
    // OUT_DIR is typically <target>/<profile>/build/<pkg>/out
    let mut dir = PathBuf::from(out_dir);
    for _ in 0..3 {
        if !dir.pop() {
            return;
        }
    }
    for dll in ["AdbWinApi.dll", "AdbWinUsbApi.dll"] {
        let src = manifest_dir.join("binaries").join(dll);
        if src.exists() {
            let _ = std::fs::copy(&src, dir.join(dll));
        }
    }
}
