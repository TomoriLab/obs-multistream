use std::env;
use std::error::Error;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::Command;

fn run(command: &mut Command) -> io::Result<()> {
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("CMake failed with {status}")))
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=native");
    println!("cargo::rerun-if-env-changed=CMAKE_PREFIX_PATH");
    println!("cargo::rerun-if-env-changed=CMAKE_GENERATOR");
    if env::var_os("CARGO_FEATURE_NATIVE").is_none() {
        return Ok(());
    }
    let out = PathBuf::from(env::var("OUT_DIR")?).join("bridge");
    let mut configure = Command::new("cmake");
    configure
        .args(["-S", "native", "-B"])
        .arg(&out)
        .arg("-DCMAKE_BUILD_TYPE=Release");
    let os = env::var("CARGO_CFG_TARGET_OS")?;
    if os == "macos" {
        configure.arg("-DCMAKE_OSX_ARCHITECTURES=arm64");
    }
    run(&mut configure)?;
    run(Command::new("cmake")
        .arg("--build")
        .arg(&out)
        .args(["--config", "Release"]))?;
    for line in fs::read_to_string(out.join("link-Release.txt"))?.lines() {
        if !line.is_empty() {
            println!("cargo::rustc-link-arg={line}");
        }
    }
    match os.as_str() {
        "linux" => {
            println!("cargo::rustc-link-lib=stdc++");
            println!("cargo::rustc-link-lib=dl");
        }
        "macos" => println!("cargo::rustc-link-lib=c++"),
        _ => {}
    }
    Ok(())
}
