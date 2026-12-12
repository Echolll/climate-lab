use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=packaging/icon.rc");
    println!("cargo:rerun-if-changed=assets/climate-lab.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut compiler;
    let resource;
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        resource = out.join("icon.res");
        compiler = Command::new("rc.exe");
        compiler.args(["/nologo", "/fo"]).arg(&resource).arg("packaging/icon.rc");
    } else {
        resource = out.join("icon.o");
        compiler = Command::new(env::var_os("WINDRES").unwrap_or_else(|| "windres".into()));
        // This resource has no macros or includes. MinGW can read it without GCC.
        if cfg!(windows) {
            compiler.args(["--preprocessor=type", "-i", r"packaging\icon.rc"]);
        } else {
            compiler.args(["-i", "packaging/icon.rc"]);
        }
        let format = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
            "x86" => "pe-i386",
            "x86_64" => "pe-x86-64",
            _ => panic!("unsupported MinGW target"),
        };
        compiler.args(["-F", format, "-O", "coff", "-o"]).arg(&resource);
    }
    let result = compiler.status().expect("Windows resource compiler required (rc.exe or windres)");
    assert!(result.success(), "failed to compile the application icon");
    println!("cargo:rustc-link-arg-bin=climate-lab={}", resource.display());
}
