fn main() {
    println!("cargo:rerun-if-env-changed=POO_WINDOWS_SIGNER_SHA1");
    if let Ok(value) = std::env::var("POO_WINDOWS_SIGNER_SHA1") {
        let thumb: String = value
            .chars()
            .filter(|c| !c.is_whitespace() && *c != ':')
            .collect::<String>()
            .to_ascii_uppercase();
        if thumb.is_empty() {
            return;
        }
        if thumb.len() != 40 || !thumb.chars().all(|c| c.is_ascii_hexdigit()) {
            panic!("POO_WINDOWS_SIGNER_SHA1 must be a 40-character SHA-1 thumbprint");
        }
        println!("cargo:rustc-env=POO_WINDOWS_SIGNER_SHA1={}", thumb);
    }
}
