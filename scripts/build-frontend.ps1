# [DEPRECATED] Legacy ws-next Vue 3 / Tauri 2 frontend build script (PowerShell 5.1 compatible).
# The legacy Tauri 2 / Vue 3 / WebUI directories (apps/ws-desktop/{src-tauri,frontend,webui})
# have been removed after migrating the desktop console to pure Rust + egui.
#
# Build the pure Rust egui desktop binary instead:
#   cargo build --manifest-path apps/ws-desktop/Cargo.toml -j 4
#
# Note: crates/ws-server/static/index.html remains untouched for standalone ws-server WebUI mode.

param(
    [switch]$Install
)

$ErrorActionPreference = "Stop"

Write-Warning "scripts/build-frontend.ps1 is deprecated: the legacy Tauri 2 / Vue 3 / WebUI frontend has been removed."
if ($Install) {
    Write-Host "Note: -Install is ignored; Node.js / npm dependencies are no longer used by ws-desktop."
}
Write-Host "Please build the pure Rust egui desktop client instead:"
Write-Host "  cargo build --manifest-path apps/ws-desktop/Cargo.toml -j 4"
exit 0
