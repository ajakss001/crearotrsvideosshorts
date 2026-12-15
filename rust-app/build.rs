fn main() {
    #[cfg(windows)]
    {
        let ico = std::path::Path::new("../frontend/favicon.ico");
        if ico.exists() {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("../frontend/favicon.ico");
            if let Err(e) = res.compile() {
                println!("cargo:warning=Failed to embed Windows icon: {e}");
            }
        }
    }
}
