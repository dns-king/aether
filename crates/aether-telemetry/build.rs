use std::{env, process::Command};
fn main() {
    println!(
        "cargo:rustc-env=AETHER_PROFILE={}",
        env::var("PROFILE").unwrap_or_default()
    );
    if let Ok(output) = Command::new(env::var_os("RUSTC").unwrap_or_default())
        .arg("--version")
        .output()
    {
        println!(
            "cargo:rustc-env=AETHER_RUSTC={}",
            String::from_utf8_lossy(&output.stdout).trim()
        );
    }
}
