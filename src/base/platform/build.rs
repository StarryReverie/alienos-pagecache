use std::{env, fs, path::Path};

fn main() {
    // PLATFORM selects the cfg for this crate.
    println!("cargo:rerun-if-env-changed=PLATFORM");
    // LOG is read at compile time by logger.rs.
    println!("cargo:rerun-if-env-changed=LOG");
    println!("cargo:rerun-if-env-changed=K3_INITRD_PATH");

    let outdir = env::var("OUT_DIR").unwrap();
    if let Ok(initrd_path) = env::var("K3_INITRD_PATH") {
        println!("cargo:rerun-if-changed={}", initrd_path);
        let escaped = initrd_path.replace('\\', "\\\\").replace('"', "\\\"");
        let generated = format!(
            "pub static INITRD: &[u8] = include_bytes!(\"{}\");\n",
            escaped
        );
        fs::write(Path::new(&outdir).join("k3_initrd.rs"), generated).unwrap();
    } else if env::var_os("CARGO_FEATURE_K3_INITRD").is_some() {
        panic!("K3_INITRD_PATH is required when the k3-initrd feature is enabled");
    }

    let platform = env::var("PLATFORM").unwrap_or_else(|_| "qemu_riscv".to_string());
    println!("cargo::rustc-cfg={}", platform);
}
