fn main() {
    // app icon + name in the exe
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        if std::path::Path::new("icon.ico").exists() {
            res.set_icon("icon.ico");
        }
        let _ = res.compile();
    }
    println!("cargo:rerun-if-changed=lang");
    // man hinh chinh chon khi tao du an (desktop / mobile / both): app dien thoai khong co nut dong / thu nho / phong to
    println!("cargo:rustc-env=LEE_SCREEN=desktop");
}
