fn main() {
    println!("cargo::rerun-if-changed=assets/kurulumcu.ico");
    println!("cargo::rerun-if-changed=assets/kurulumcu.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("assets/kurulumcu.ico")
        .set_manifest_file("assets/kurulumcu.manifest")
        .set("ProductName", "Kurulumcu")
        .set("FileDescription", "Kurulumcu")
        .set("LegalCopyright", "MIT License");
    if let Err(error) = resource.compile() {
        panic!("Windows kaynakları derlenemedi: {error}");
    }
}
