use std::process::Command;

fn main() {
    let out = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .expect("rustc --print sysroot failed");
    let sysroot = String::from_utf8(out.stdout).unwrap();
    let sysroot = sysroot.trim();

    // libLLVM-*.so 在这里
    println!("cargo:rustc-link-search=native={sysroot}/lib");

    // 运行时也去这里找 .so
    println!("cargo:rustc-link-arg=-Wl,-rpath,{sysroot}/lib");
}