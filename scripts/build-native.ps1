# ws-next native helper build (self-developed BOF / reflective DLL JNI bridge)
# Steps: compile assets/runtime/java/native/wsnext_native.c -> wsnext_native_x64.dll,
#        embed gzip+base64 into BofModule.java / ReflectiveDllModule.java,
#        recompile Java runtime classes (JDK 6 classfile target).
$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $RepoRoot

$Gcc = "D:\work\tools\w64devkit\w64devkit\bin\x86_64-w64-mingw32-gcc.exe"
$JdkHome = $env:JAVA_HOME
if (-not $JdkHome -or -not (Test-Path (Join-Path $JdkHome "include\jni.h"))) {
    $JdkHome = "C:\Program Files\Java\jdk-1.8"
}
$Java = (Get-Command javac -ErrorAction SilentlyContinue)
if ($null -eq $Java) {
    $JavaCmd = Join-Path $JdkHome "bin\javac.exe"
} else {
    $JavaCmd = $Java.Source
}

$NativeDir = Join-Path $RepoRoot "assets\runtime\java\native"
$Dll = Join-Path $NativeDir "wsnext_native_x64.dll"
Write-Host "[1/3] Building native helper -> $Dll"
& $Gcc -shared -O2 -D_WIN32_WINNT=0x0601 `
    "-I$(Join-Path $JdkHome 'include')" "-I$(Join-Path $JdkHome 'include\win32')" `
    (Join-Path $NativeDir "wsnext_native.c") -o $Dll -ladvapi32 -static-libgcc
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[2/3] Embedding gzip+base64 into Java module sources"
python (Join-Path $PSScriptRoot "gen-native-embed.py")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[3/3] Compiling Java runtime classes (JDK 6 target)"
$SrcDir = Join-Path $RepoRoot "assets\runtime\java\src"
$ClassesDir = Join-Path $RepoRoot "assets\runtime\java\classes"
$Files = Get-ChildItem -Path $SrcDir -Recurse -Filter "*.java" -File | ForEach-Object { $_.FullName }
& $JavaCmd -encoding UTF-8 -source 1.6 -target 1.6 -d $ClassesDir @Files
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Write-Host "Done. Rebuild Rust binaries to embed updated module classes."
