use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=YORO_BUILD_MANIFEST");
    let manifest = match env::var("YORO_BUILD_MANIFEST") {
        Ok(path) => {
            println!("cargo:rerun-if-changed={path}");
            fs::read_to_string(path).expect("read test build manifest")
        }
        Err(_) => format!(
            r#"{{"version":"{}","buildId":"dev-unversioned","builtAt":"unrecorded","sourceSha256":"unrecorded","gitRevision":"unrecorded"}}"#,
            env::var("CARGO_PKG_VERSION").unwrap()
        ),
    };
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("build-info.json"),
        manifest,
    )
    .expect("write embedded build manifest");
}
