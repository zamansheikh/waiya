//! What the app knows about the engine. Sessions, audio and events come in phase 1 (`docs/PLAN.md`).

/// The engine port the app runs, and the upstream release it follows.
pub struct EngineInfo {
    /// This port's version.
    pub port_version: String,
    /// The `@tilawa/core` release the port follows.
    pub upstream_sdk: String,
    /// The upstream engine commit the port is checked against.
    pub upstream_commit: String,
}

#[flutter_rust_bridge::frb(sync)]
pub fn engine_info() -> EngineInfo {
    EngineInfo {
        port_version: tilawa_engine::VERSION.to_owned(),
        upstream_sdk: tilawa_engine::UPSTREAM_SDK_VERSION.to_owned(),
        upstream_commit: tilawa_engine::UPSTREAM_ENGINE_COMMIT.to_owned(),
    }
}

#[flutter_rust_bridge::frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}
