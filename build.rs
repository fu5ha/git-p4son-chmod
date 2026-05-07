fn main() {
    // libgit2 uses Windows security, registry, and legacy CryptoAPI functions.
    // libgit2-sys does not always emit this link dependency when built with the
    // reduced feature set used by this tool, so link it explicitly.
    #[cfg(windows)]
    println!("cargo:rustc-link-lib=advapi32");
}
