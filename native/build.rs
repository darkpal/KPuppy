//! Sets KPUPPY_PACKAGE_VERSION, the version written to appinfo.json.
//!
//! webOS accepts only three numbers there, so test builds (the
//! `test-channel` feature) add 9000 to the patch number: 0.1.0 becomes
//! 0.1.9000 and can never be mistaken for a release. scripts/build-webos.sh
//! computes the same value and passes it in; a plain `cargo build` gets it
//! from here.
//!
//! Compiles csrc/jpeg.c against the libjpeg-turbo that mozjpeg-sys builds.

fn main() {
    println!("cargo:rerun-if-changed=csrc/jpeg.c");
    let headers = std::env::var_os("DEP_JPEG_INCLUDE").expect("mozjpeg-sys tells where its headers are");
    cc::Build::new().file("csrc/jpeg.c").includes(std::env::split_paths(&headers)).compile("kpuppy_jpeg");
    println!("cargo:rerun-if-env-changed=KPUPPY_PACKAGE_VERSION");
    let given = std::env::var("KPUPPY_PACKAGE_VERSION").ok().filter(|v| !v.is_empty());
    let version = given.unwrap_or_else(|| {
        let part = |name: &str| std::env::var(name).expect("cargo sets the version parts");
        let patch: u32 = part("CARGO_PKG_VERSION_PATCH").parse().expect("numeric patch version");
        let test = std::env::var_os("CARGO_FEATURE_TEST_CHANNEL").is_some();
        let patch = if test { patch + 9000 } else { patch };
        format!("{}.{}.{patch}", part("CARGO_PKG_VERSION_MAJOR"), part("CARGO_PKG_VERSION_MINOR"))
    });
    println!("cargo:rustc-env=KPUPPY_PACKAGE_VERSION={version}");
}
