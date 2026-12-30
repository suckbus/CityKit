fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/CityKit.ico");
        res.set("ProductName", "CityKit");
        res.set("FileDescription", "CityKit 启动器与运行库工具箱");
        res.set("OriginalFilename", "CityKit.exe");
        if let Err(e) = res.compile() {
            println!("cargo:warning=winres failed: {e}");
        }
    }
}
