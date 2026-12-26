fn main() {
    println!("cargo::rustc-check-cfg=cfg(pgm_cpp)");
    println!("cargo::rerun-if-env-changed=PGM_CPP_INCLUDE");
    // The wrapper supplies the verified headers. Plain cargo bench needs only Rust.
    let Some(include) = std::env::var_os("PGM_CPP_INCLUDE") else {
        return;
    };
    println!("cargo::rerun-if-changed=reference.cpp");
    println!(
        "cargo::rerun-if-changed={}",
        std::path::Path::new(&include).display()
    );
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .flag("-march=native")
        .opt_level(3)
        .define("NDEBUG", None)
        .include(include)
        .file("reference.cpp")
        .compile("pgm_reference");
    println!("cargo::rustc-cfg=pgm_cpp");
}
