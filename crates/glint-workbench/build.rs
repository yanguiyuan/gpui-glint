fn main() {
    // Cargo feature unification (including --all-features) must preserve Workbench branding.
    let api = cfg!(all(feature = "edition-api", not(feature = "default")));
    let name = if api { "Glint API" } else { "Glint Workbench" };
    println!("cargo:rustc-check-cfg=cfg(glint_api_product)");
    if api {
        println!("cargo:rustc-cfg=glint_api_product");
    }
    println!("cargo:rustc-env=GLINT_PRODUCT_NAME={name}");
    println!("cargo:rerun-if-changed=../glint-api/assets/glint-api-icon.ico");
    #[cfg(target_os = "windows")]
    {
        use winresource::{VersionInfo, WindowsResource};
        let mut resources = WindowsResource::new();
        resources
            .set_icon("../glint-api/assets/glint-api-icon.ico")
            .set("ProductName", name)
            .set("FileDescription", name)
            .set("OriginalFilename", "glint-workbench.exe");
        if api {
            // The existing updater checks the installed PE version against the API release tag.
            println!("cargo:rerun-if-changed=../glint-api/Cargo.toml");
            let version = include_str!("../glint-api/Cargo.toml")
                .lines()
                .find_map(|line| line.strip_prefix("version = \""))
                .and_then(|value| value.strip_suffix('"'))
                .expect("missing glint-api package version");
            let mut parts = version.split('.');
            let mut numeric = 0_u64;
            for shift in [48, 32, 16] {
                let part = parts
                    .next()
                    .and_then(|s| s.parse::<u16>().ok())
                    .expect("expected major.minor.patch");
                numeric |= u64::from(part) << shift;
            }
            resources
                .set("OriginalFilename", "glint-api.exe")
                .set("ProductVersion", version)
                .set("FileVersion", version)
                .set_version_info(VersionInfo::PRODUCTVERSION, numeric)
                .set_version_info(VersionInfo::FILEVERSION, numeric);
        }
        resources
            .compile()
            .expect("failed to compile Windows application resources");
    }
}
