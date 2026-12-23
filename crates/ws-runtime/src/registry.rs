//! Runtime driver registry: selects a `RuntimeDriver` from a `ShellProfile`
//! (payload/runtime/cryption) or `RuntimeKind`.

use std::sync::Arc;

use ws_core::model::{RuntimeKind, ShellProfile};

use crate::json_driver::JsonDriver;
use crate::traits::RuntimeDriver;
use crate::wsnp::WsDriver;

/// Built-in runtime driver families.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DriverKind {
    /// ws-next native WSNP v1 JSON-over-codec driver (`WsDriver`).
    Wsnp,
    /// Generic JSON `Operation` <-> `OperationResult` driver (`JsonDriver`).
    Json,
}

impl DriverKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            DriverKind::Wsnp => "wsnp",
            DriverKind::Json => "json",
        }
    }
}

const BUILTIN_DRIVER_NAMES: &[&str] = &["wsnp", "json"];

/// List registered built-in driver names.
pub fn driver_names() -> &'static [&'static str] {
    BUILTIN_DRIVER_NAMES
}

/// Choose which driver family handles `profile`.
///
/// `payload = "json"` selects the loopback JSON driver; everything else
/// (including the self-designed WSNP runtime) uses `WsDriver`.
pub fn select_driver_kind(profile: &ShellProfile) -> DriverKind {
    let payload = profile.payload.trim().to_ascii_lowercase();
    match payload.as_str() {
        "json" | "json_driver" | "json-driver" | "loopback" => DriverKind::Json,
        "wsnp" | "wsdriver" | "ws_driver" | "ws-driver" => DriverKind::Wsnp,
        _ => DriverKind::Wsnp,
    }
}

/// Registry scaffold resolving runtime drivers by `ShellProfile`, `DriverKind`, name, or `RuntimeKind`.
#[derive(Debug, Default, Clone)]
pub struct DriverRegistry;

impl DriverRegistry {
    pub fn new() -> Self {
        Self
    }

    pub fn driver_names(&self) -> &'static [&'static str] {
        driver_names()
    }

    pub fn driver_by_kind(
        &self,
        kind: DriverKind,
        _runtime: RuntimeKind,
    ) -> Arc<dyn RuntimeDriver> {
        match kind {
            DriverKind::Wsnp => Arc::new(WsDriver::new()),
            DriverKind::Json => Arc::new(JsonDriver),
        }
    }

    pub fn driver_by_name(
        &self,
        name: &str,
        runtime: RuntimeKind,
    ) -> Option<Arc<dyn RuntimeDriver>> {
        let kind = match name.trim().to_ascii_lowercase().as_str() {
            "wsnp" | "wsdriver" | "ws_driver" | "ws-driver" => DriverKind::Wsnp,
            "json" | "json_driver" | "json-driver" | "loopback" => DriverKind::Json,
            _ => return None,
        };
        Some(self.driver_by_kind(kind, runtime))
    }

    pub fn driver_for_profile(&self, profile: &ShellProfile) -> Arc<dyn RuntimeDriver> {
        let kind = select_driver_kind(profile);
        self.driver_by_kind(kind, profile.runtime)
    }

    pub fn driver_for_runtime(&self, _runtime: RuntimeKind) -> Arc<dyn RuntimeDriver> {
        Arc::new(WsDriver::new())
    }
}

/// Select and construct a `RuntimeDriver` for a `ShellProfile`.
pub fn driver_for_profile(profile: &ShellProfile) -> Arc<dyn RuntimeDriver> {
    DriverRegistry::new().driver_for_profile(profile)
}

/// Default runtime driver for a `RuntimeKind`.
///
/// Uses the ws-next native WSNP v1 driver (`WsDriver`); `JsonDriver` remains available
/// for generic JSON endpoints and loopback tests.
pub fn driver_for_runtime(runtime: RuntimeKind) -> Arc<dyn RuntimeDriver> {
    DriverRegistry::new().driver_for_runtime(runtime)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_driver_kind_from_profile_payload() {
        let mut profile = ShellProfile::default();
        assert_eq!(select_driver_kind(&profile), DriverKind::Wsnp);

        profile.payload = "json".into();
        assert_eq!(select_driver_kind(&profile), DriverKind::Json);

        profile.payload = "loopback".into();
        assert_eq!(select_driver_kind(&profile), DriverKind::Json);

        profile.payload = "wsnp".into();
        assert_eq!(select_driver_kind(&profile), DriverKind::Wsnp);

        profile.payload = "legacy".into();
        assert_eq!(select_driver_kind(&profile), DriverKind::Wsnp);
    }

    #[test]
    fn cryption_json_does_not_force_json_driver() {
        let profile = ShellProfile {
            payload: "java".into(),
            cryption: "json".into(),
            ..Default::default()
        };
        assert_eq!(select_driver_kind(&profile), DriverKind::Wsnp);
    }

    #[test]
    fn driver_available_for_every_runtime_and_builtin_name() {
        let reg = DriverRegistry::new();
        for rt in [
            RuntimeKind::Java,
            RuntimeKind::NetFramework,
            RuntimeKind::NetCore,
            RuntimeKind::NodeJs,
            RuntimeKind::Php,
            RuntimeKind::Asp,
            RuntimeKind::Aspx,
        ] {
            let _ = driver_for_runtime(rt);
            for name in reg.driver_names() {
                assert!(reg.driver_by_name(name, rt).is_some());
            }
        }
        assert!(reg.driver_by_name("unknown", RuntimeKind::Java).is_none());
    }
}
