fn main() {
    println!("cargo:rerun-if-changed=../../packaging/windows/mico.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../packaging/windows/mico.ico"
        ))
        .compile()
        .expect("embed Mico application icon");
}
