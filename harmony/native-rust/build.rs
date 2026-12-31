use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=src/napi_bridge.c");
    // Rebuild when frontend dist/ changes so rust-embed picks up latest UI
    println!("cargo:rerun-if-changed=../../dist/index.html");

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env != "ohos" {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));

    cc::Build::new()
        .file("src/napi_bridge.c")
        .cargo_metadata(false)
        .compile("napi_bridge");

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static:+whole-archive=napi_bridge");
    println!("cargo:rustc-link-lib=dylib=ace_napi.z");
    println!("cargo:rustc-link-lib=dylib=hilog_ndk.z");
}
