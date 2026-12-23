fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-changed=src/settings.rc");
    println!("cargo:rerun-if-changed=src/app.manifest");
    winresource::WindowsResource::new()
        .set_icon("assets/logo.ico")
        .set_icon_with_id("assets/stopped.ico", "2")
        .set_icon_with_id("assets/paused.ico", "3")
        .set_icon_with_id("assets/error.ico", "4")
        .set_icon_with_id("assets/syncing.ico", "5")
        .set_manifest_file("src/app.manifest")
        .append_rc_content(include_str!("src/settings.rc"))
        .compile()
}
