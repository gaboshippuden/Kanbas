//! Embed the app icon in the Windows executable (Explorer, desktop
//! shortcuts, pinned taskbar). The window icon is set at runtime in main.rs.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon/kanbas.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon/kanbas.ico");
        if let Err(e) = res.compile() {
            // Don't fail the build over an icon (e.g. no Windows SDK `rc.exe`).
            println!("cargo:warning=couldn't embed the app icon: {e}");
        }
    }
}
