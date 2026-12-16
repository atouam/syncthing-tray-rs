fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=assets");
    winresource::WindowsResource::new()
        .set_icon("assets/logo.ico")
        .set_icon_with_id("assets/stopped.ico", "2")
        .set_icon_with_id("assets/paused.ico", "3")
        .set_icon_with_id("assets/error.ico", "4")
        .compile()
}
