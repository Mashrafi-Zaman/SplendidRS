use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/splendid.ico");
    println!("cargo:rerun-if-changed=assets/splendid.manifest");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let res_obj = out_dir.join("splendid_res.o");

    let windres_candidates = [
        "windres.exe",
        "windres",
        "x86_64-w64-mingw32-windres",
        r"C:\Users\MASHRA~1\AppData\Local\MICROS~1\WinGet\Packages\BRECHT~1.SOU\mingw64\bin\windres.exe",
    ];

    for bin in windres_candidates {
        if let Ok(status) = Command::new(bin)
            .current_dir(&manifest_dir)
            .args([
                "-i",
                "assets/app.rc",
                "-I",
                "assets",
                "-o",
                res_obj.to_str().unwrap(),
                "-O",
                "coff",
            ])
            .status()
        {
            if status.success() {
                println!("cargo:rustc-link-arg-bin=SplendidRS={}", res_obj.display());
                return;
            }
        }
    }

    println!("cargo:warning=windres.exe not found; building without embedded .ico resource");
}
