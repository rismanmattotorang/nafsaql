//! Embeds the app icon in Nafs-Aql.exe on Windows (taskbar, Alt-Tab, Explorer). Nothing to do elsewhere: the macOS
//! bundle carries AppIcon.icns and the app sets its Dock icon at run time (`nafs_desktop::dock_icon`).

fn main() {
    println!("cargo:rerun-if-changed=packaging/windows/nafs-aql.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("packaging/windows/nafs-aql.ico");
        res.set("FileDescription", "Nafs-Aql");
        res.set("ProductName", "Nafs-Aql");
        res.set("CompanyName", "Dirac R&D Team");
        if let Err(e) = res.compile() {
            println!("cargo:warning=app icon not embedded: {e}");
        }
    }
}
