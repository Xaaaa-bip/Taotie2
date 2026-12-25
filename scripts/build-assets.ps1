# ws-next asset build script (PowerShell 5.1 compatible)
# Compile assets/runtime/java/src -> assets/runtime/java/classes with JDK 6 (classfile 50.0, JDK 6-17 compatible)

param(
    [switch]$UpdateManifest
)

$ErrorActionPreference = "Stop"
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
try {
    [Console]::OutputEncoding = $utf8NoBom
} catch {
    # Non-interactive host without a console handle
}
$OutputEncoding = $utf8NoBom
$env:PATH = "D:\work\tools\w64devkit\w64devkit\bin;C:\Users\nox\.cargo\bin;$env:PATH"

$RepoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $RepoRoot

# --- Step 1: Compile Java runtime (WSNP v1, JDK 6 source/target) ---
$JavaSrcDir = Join-Path $RepoRoot "assets\runtime\java\src"
$JavaClassesDir = Join-Path $RepoRoot "assets\runtime\java\classes"

if (-not (Test-Path $JavaSrcDir)) {
    Write-Error "Java runtime source directory not found: $JavaSrcDir"
    exit 1
}

$javacCmd = Get-Command javac -ErrorAction SilentlyContinue
if ($null -eq $javacCmd) {
    Write-Error "javac not found in PATH (JDK 6+ required; sources target 1.6)."
    exit 1
}

$javaFiles = Get-ChildItem -Path $JavaSrcDir -Recurse -Filter "*.java" -File | Sort-Object FullName
if ($null -eq $javaFiles -or $javaFiles.Count -eq 0) {
    Write-Error "No .java source files found under $JavaSrcDir"
    exit 1
}

if (-not (Test-Path $JavaClassesDir)) {
    New-Item -ItemType Directory -Force -Path $JavaClassesDir | Out-Null
}

$srcArgs = @()
foreach ($f in $javaFiles) {
    $srcArgs += $f.FullName
}

Write-Host "[1/2] Compiling $($srcArgs.Count) Java runtime sources -> assets/runtime/java/classes"
& javac -encoding UTF-8 -source 1.6 -target 1.6 -g:none -d $JavaClassesDir @srcArgs
if ($LASTEXITCODE -ne 0) {
    Write-Error "javac failed with exit code $LASTEXITCODE"
    exit $LASTEXITCODE
}

$classFiles = Get-ChildItem -Path $JavaClassesDir -Recurse -Filter "*.class" -File | Sort-Object FullName
Write-Host "      Compiled $($classFiles.Count) class files."

if ($UpdateManifest) {
    $genScript = Join-Path $RepoRoot "scripts\gen-manifest.py"
    $pyExe = "C:\Users\nox\AppData\Local\Programs\Python\Python312\python.exe"
    if (-not (Test-Path -LiteralPath $pyExe)) {
        $pyCmd = Get-Command python -ErrorAction SilentlyContinue
        if ($null -ne $pyCmd) {
            $pyExe = $pyCmd.Source
        } else {
            Write-Error "Python 3.12 not found to run $genScript"
            exit 1
        }
    }
    & $pyExe $genScript --summary
    if ($LASTEXITCODE -ne 0) {
        Write-Error "gen-manifest.py failed with exit code $LASTEXITCODE"
        exit $LASTEXITCODE
    }
}

Write-Host "Asset build complete."
exit 0
