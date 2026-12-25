fn main() {
    println!("cargo:rerun-if-changed=assets/logo.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/logo.ico");
    res.set("ProductName", "tr-manga-client");
    res.set("FileDescription", "tr-manga-client");
    if let Err(err) = res.compile() {
        panic!("failed to compile Windows resources: {err}");
    }
}
