fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon_with_id("assets/icon.ico", "1");
        r.set("ProductName", "defend lyrics").set("FileDescription", "defend lyrics").set("LegalCopyright", "AGPL-3.0-or-later");
        r.compile().expect("the exe's icon and details");
    }
}
