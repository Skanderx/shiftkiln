fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(all(target_os = "macos", feature = "desktop"))]
    {
        let source = "src/desktop/preview/view.m";
        println!("cargo:rerun-if-changed={source}");
        cc::Build::new()
            .file(source)
            .flag("-fobjc-arc")
            .compile("shiftkiln_preview");
        println!("cargo:rustc-link-lib=framework=WebKit");
        println!("cargo:rustc-link-lib=framework=AppKit");
    }
}
