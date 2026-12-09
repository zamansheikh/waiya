fn main() {
    // Microsoft's static iOS build of ONNX Runtime (tools/fetch-ort-ios.sh) also calls UIKit (UIDevice) and the
    // Network framework (nw_path_*), which ort-sys doesn't link. Anything linking this crate for iOS needs them.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        println!("cargo:rustc-link-lib=framework=UIKit");
        println!("cargo:rustc-link-lib=framework=Network");
    }
}
