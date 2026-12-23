# ws-next build/test gate (GNU toolchain on Windows).
$ErrorActionPreference = "Stop"
$env:PATH = "D:\work\tools\w64devkit\w64devkit\bin;C:\Users\nox\.cargo\bin;$env:PATH"
Set-Location (Split-Path -Parent $PSScriptRoot)

cargo fmt --all -- --check
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

cargo clippy --workspace --all-targets -j 4 -- -D warnings
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

cargo test --workspace -j 4
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

if (Test-Path -LiteralPath "apps\ws-desktop\Cargo.toml") {
    cargo fmt --manifest-path apps/ws-desktop/Cargo.toml --all -- --check
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    cargo clippy --manifest-path apps/ws-desktop/Cargo.toml --all-targets -j 4 -- -D warnings
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    cargo test --manifest-path apps/ws-desktop/Cargo.toml -j 4
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

exit 0
