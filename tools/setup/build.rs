//! Embeds the Koda FX NSIS installer (the payload) and the version it installs.
//!
//! `KODA_SETUP_PAYLOAD` is the path of the NSIS installer to embed. Without it the payload is
//! empty: the setup still builds (for `cargo check`, clippy and tests) and reports at run time
//! that it has nothing to install. `scripts/build-setup.ps1` sets it.

use std::env;
use std::fs;
use std::path::PathBuf;

const PAYLOAD_ENV: &str = "KODA_SETUP_PAYLOAD";
const APP_EXE_ENV: &str = "KODA_SETUP_APP_EXE";
const APP_CONFIG: &str = "../../app/src-tauri/tauri.conf.json";

fn main() {
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let payload = out_dir.join("payload.bin");

    println!("cargo:rerun-if-env-changed={PAYLOAD_ENV}");
    match env::var_os(PAYLOAD_ENV) {
        Some(source) => {
            println!(
                "cargo:rerun-if-changed={}",
                PathBuf::from(&source).display()
            );
            fs::copy(&source, &payload).unwrap_or_else(|error| {
                panic!(
                    "cannot read the payload {}: {error}",
                    source.to_string_lossy()
                )
            });
        }
        None => fs::write(&payload, []).expect("cannot write the empty payload"),
    }

    // Size of the installed executable, used to estimate the copy progress (0 = unknown).
    println!("cargo:rerun-if-env-changed={APP_EXE_ENV}");
    let app_exe_size = env::var_os(APP_EXE_ENV)
        .and_then(|path| fs::metadata(path).ok())
        .map_or(0, |meta| meta.len());
    println!("cargo:rustc-env=KODA_SETUP_APP_EXE_SIZE={app_exe_size}");

    println!("cargo:rerun-if-changed={APP_CONFIG}");
    let config: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(APP_CONFIG).expect("cannot read the app config"))
            .expect("the app config is not JSON");
    let version = config["version"]
        .as_str()
        .expect("the app config has no version");
    println!("cargo:rustc-env=KODA_SETUP_APP_VERSION={version}");

    tauri_build::build();
}
