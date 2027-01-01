//! Compiles the shaders with Windows' own compiler, so the app doesn't spend its start doing it, and
//! adds the icon, the manifest and the export RTSS reads. A cross-compile from Linux leaves the shaders
//! to be compiled at start.

use std::path::PathBuf;

const SHADERS: [(&str, &str, &str); 12] = [
    ("src/video.hlsl", "vs", "vs_4_0"),
    ("src/video.hlsl", "ps", "ps_4_0"),
    ("src/video.hlsl", "ps_small", "ps_4_0"),
    ("src/video.hlsl", "ps_blur", "ps_4_0"),
    ("src/ui/ui.hlsl", "ui_vs", "vs_4_0"),
    ("src/ui/ui.hlsl", "ui_ps", "ps_4_0"),
    ("src/e4d/scene.hlsl", "scene_vs", "vs_4_0"),
    ("src/e4d/scene.hlsl", "scene_ps", "ps_4_0"),
    ("src/e4d/scene.hlsl", "scene_plain", "ps_4_0"),
    ("src/e4d/scene.hlsl", "scene_depth", "ps_4_0"),
    ("src/e4d/scene.hlsl", "flat_vs", "vs_4_0"),
    ("src/e4d/scene.hlsl", "flat_ps", "ps_4_0"),
];

#[cfg(windows)]
fn compile(src: &[u8], entry: &str, target: &str) -> Vec<u8> {
    use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
    use windows::core::PCSTR;
    let (e, t) = (format!("{entry}\0"), format!("{target}\0"));
    let (mut code, mut err) = (None, None);
    // SAFETY: the source and names outlive the call, and the blobs are read within their own size.
    unsafe {
        let blob = |b: &windows::Win32::Graphics::Direct3D::ID3DBlob| {
            std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()).to_vec()
        };
        let r = D3DCompile(
            src.as_ptr().cast(),
            src.len(),
            PCSTR::null(),
            None,
            None,
            PCSTR(e.as_ptr()),
            PCSTR(t.as_ptr()),
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &raw mut code,
            Some(&raw mut err),
        );
        let why = err.map_or_else(String::new, |b| String::from_utf8_lossy(&blob(&b)).into_owned());
        assert!(r.is_ok(), "{entry}: {why}");
        blob(&code.expect("no shader"))
    }
}
#[cfg(not(windows))]
fn compile(_: &[u8], _: &str, _: &str) -> Vec<u8> {
    Vec::new()
}

fn main() {
    println!("cargo:rerun-if-changed=src/video.hlsl");
    println!("cargo:rerun-if-changed=src/ui/ui.hlsl");
    println!("cargo:rerun-if-changed=src/e4d/scene.hlsl");
    println!("cargo:rerun-if-changed=radplayer.rc");
    println!("cargo:rerun-if-changed=radplayer.manifest");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    for (file, entry, target) in SHADERS {
        let src = std::fs::read(file).expect(file);
        std::fs::write(out.join(format!("{entry}.cso")), compile(&src, entry, target)).expect("write shader");
    }
    // RTSS looks for this in the exe's exports, and an exe exports nothing unless told to (`main.rs`)
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        println!("cargo:rustc-link-arg=/EXPORT:RTSSHooksCompatibility,DATA");
    }
    embed_resource::compile("radplayer.rc", embed_resource::NONE).manifest_optional().expect("resources");
}
