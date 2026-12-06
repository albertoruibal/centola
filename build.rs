fn main() {
    println!("cargo:rerun-if-changed=packaging/windows/centola.ico");
    println!("cargo:rerun-if-changed=packaging/windows/centola.manifest");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");

    // Build scripts run on the host, so check the target OS at runtime rather
    // than with cfg(target_os = "windows").
    if !matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("windows")
    ) {
        return;
    }

    let manifest_dir =
        std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo");
    let icon = format!("{manifest_dir}/packaging/windows/centola.ico");
    let manifest = format!("{manifest_dir}/packaging/windows/centola.manifest");

    let mut resource = winresource::WindowsResource::new();
    resource.set_icon(&icon);
    resource.set_manifest_file(&manifest);
    resource.set("ProductName", "Centola");
    resource.set(
        "FileDescription",
        "Native Git client with graph, diff, terminal, and AI review",
    );
    resource.set("CompanyName", "Centola contributors");
    resource.set("LegalCopyright", "Copyright (c) Centola contributors");
    resource.set("OriginalFilename", "centola.exe");
    resource.compile().expect("compile Windows resources");
}
