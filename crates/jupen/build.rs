use std::env;
use std::path::Path;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let out = env::var("OUT_DIR").unwrap_or_default();
    rune_i18n::codegen::generate(Path::new("i18n"), Path::new(&out)).expect("界面文字没读进来");
    // 发布时才给。见 `src/brand.rs` 和 `src/update.rs`。
    for name in ["JUPEN_TRIAL", "JUPEN_VERSION", "JUPEN_BUILD", "JUPEN_UPDATE_URL", "JUPEN_UPDATE_KEY"] {
        println!("cargo::rerun-if-env-changed={name}");
    }
    if env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        // Windows 只给主线程 1 MB 的栈，调试版画第一帧就不够用了。这里只是预留地址，用到才占内存。
        println!("cargo::rustc-link-arg-bins=/STACK:8388608");
    }
    if env::var("CARGO_CFG_WINDOWS").is_ok() {
        let version = env::var("JUPEN_VERSION").or_else(|_| env::var("CARGO_PKG_VERSION")).unwrap_or_default();
        let name = if env::var("JUPEN_TRIAL").is_ok() { "Jupen 试验版" } else { "Jupen 朱批" };
        let (icon, manifest) = (Path::new("assets/jupen.ico"), Path::new("assets/jupen.manifest"));
        let resources =
            rune_update::win_install::resources::Resources::new(icon, manifest, "jupen.exe", &version).names(name, name, "Jupen");
        rune_update::win_install::resources::embed(&resources).expect("图标和版本信息没放进去");
    }
}
