//! Metal シェーダを事前コンパイルして `$OUT_DIR/text.metallib` を生成する。
//! 必要: Xcode と Metal Toolchain（`xcodebuild -downloadComponent MetalToolchain`）。

use std::env;
use std::path::PathBuf;
use std::process::Command;

const SHADER: &str = "shaders/text.metal";

fn main() {
    println!("cargo:rerun-if-changed={SHADER}");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is set by cargo"));
    let air = out_dir.join("text.air");
    let lib = out_dir.join("text.metallib");

    run(Command::new("xcrun")
        .args(["-sdk", "macosx", "metal", "-c", "-O3"])
        .arg("-mmacosx-version-min=26.0")
        .arg(SHADER)
        .arg("-o")
        .arg(&air));
    run(Command::new("xcrun").args(["-sdk", "macosx", "metallib"]).arg(&air).arg("-o").arg(&lib));
}

fn run(cmd: &mut Command) {
    let status = cmd.status().unwrap_or_else(|e| panic!("failed to spawn {cmd:?}: {e}"));
    assert!(
        status.success(),
        "{cmd:?} failed ({status}). Is the Metal Toolchain installed? \
         Run `xcodebuild -downloadComponent MetalToolchain`."
    );
}
