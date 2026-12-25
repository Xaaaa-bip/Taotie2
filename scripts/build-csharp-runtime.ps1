# Build the modular .NET Framework runtime used by the C# payload generator/driver.
# Uses the legacy .NET 2.0 csc so the assemblies load on CLR 2.0/4.0 ASP.NET app pools.
# Output layout under assets/runtime/csharp/out:
#   relay_core.dll         - dispatcher (Runtime/Json/Wb64/Util) only
#   relay_common.dll       - shared post-ex helpers (Res/Win32/TokenCtx/PostEx3Util) + WsAsmHost.exe
#   relay_m_<module>.dll   - one assembly per runtime module, sent on first call for that module
#   WsAsmHost.exe / WsSharpWeb.exe - tiny helper hosts (the latter delivered on demand by desktop)
param(
    [string]$Csc = "C:\Windows\Microsoft.NET\Framework\v2.0.50727\csc.exe"
)
$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
$Dir = Join-Path $RepoRoot "assets\runtime\csharp"
$OutDir = Join-Path $Dir "out"
$ModDir = Join-Path $Dir "modules"
if (-not (Test-Path $Csc)) { throw "csc.exe not found: $Csc" }
New-Item -ItemType Directory -Force $OutDir | Out-Null

# Build the tiny .NET assembly host (embedded in relay_common.dll for .NET assembly spawn).
$HostSrc = Join-Path $Dir "WsAsmHost.cs"
$HostExe = Join-Path $OutDir "WsAsmHost.exe"
& $Csc /nologo /noconfig /target:exe /filealign:512 /optimize+ "/out:$HostExe" /reference:System.dll $HostSrc
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# .NET 4 variant of the tiny assembly host: selected at runtime when the hosting
# CLR is 4.x, so embedded .NET 4 dependencies (e.g. SharpEfsPotato) load correctly.
$Csc4 = "C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
$HostExe4 = Join-Path $OutDir "WsAsmHost4.exe"
if (Test-Path $Csc4) {
    & $Csc4 /nologo /noconfig /target:exe /filealign:512 /optimize+ "/out:$HostExe4" /reference:System.dll $HostSrc
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} else {
    Copy-Item $HostExe $HostExe4 -Force
}

# MalSecLogon helper: runs inside the process spawned by seclogon and dumps LSASS via the
# leaked inherited handle (built with legacy csc so it starts on CLR 2.0 and 4.x hosts).
$DumpHostSrc = Join-Path $Dir "WsDumpHost.cs"
$DumpHostExe = Join-Path $OutDir "WsDumpHost.exe"
& $Csc /nologo /noconfig /target:exe /filealign:512 /optimize+ "/out:$DumpHostExe" /reference:System.dll $DumpHostSrc
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# Build the x86 SharpWeb host (SharpWeb.dll is marked 32BITREQUIRED; delivered on demand).
$SharpHostSrc = Join-Path $Dir "WsSharpWebHost.cs"
$SharpHostExe = Join-Path $OutDir "WsSharpWeb.exe"
& $Csc /nologo /noconfig /target:exe /platform:x86 /filealign:512 /optimize+ "/out:$SharpHostExe" /reference:System.dll $SharpHostSrc
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# Remove stale artifacts from the old monolithic/large-group layout.
Get-ChildItem $OutDir -Filter "relay_m_*.dll" -ErrorAction SilentlyContinue | Remove-Item -Force
foreach ($old in @("relay_net.dll", "relay_extra.dll", "relay_postex.dll")) {
    $p = Join-Path $OutDir $old
    if (Test-Path $p) { Remove-Item $p -Force }
}

$Refs = @(
    "/reference:System.dll", "/reference:System.Data.dll", "/reference:System.Drawing.dll", "/reference:System.Xml.dll",
    "/reference:System.Web.dll", "/reference:System.Configuration.dll"
)

$CoreOut = Join-Path $OutDir "relay_core.dll"
& $Csc /nologo /noconfig /target:library /filealign:512 /optimize+ "/out:$CoreOut" @Refs (Join-Path $Dir "RelayCore.cs")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$CommonOut = Join-Path $OutDir "relay_common.dll"
$CommonArgs = @("/nologo", "/noconfig", "/target:library", "/filealign:512", "/optimize+", "/out:$CommonOut", "/reference:$CoreOut") + $Refs + @(
    (Join-Path $ModDir "PostExCommon.cs")
)
$CommonArgs += ("/resource:" + $HostExe + ",WsAsmHost.exe")
$CommonArgs += ("/resource:" + $HostExe4 + ",WsAsmHost4.exe")
$CommonArgs += ("/resource:" + $DumpHostExe + ",WsDumpHost.exe")
& $Csc @CommonArgs
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$BaseModules = @("info", "cmdexec", "fileman", "taskmanager",
    "interactive_shell", "tcp_proxy", "socks5", "http_proxy", "zip", "database", "portscan", "avscan", "peexec", "screen")
$PostExModules = @("tokenmanager", "shellcode", "bof", "reflective_dll", "memoryspider",
    "evalcode", "policyprobe", "machinekey", "enumdatabaseconn", "kingdee", "sharpweb", "memshell", "ghostwebshell", "mimikatz", "process_inject", "presets")

foreach ($mod in $BaseModules) {
    $Out = Join-Path $OutDir ("relay_m_" + $mod + ".dll")
    $ArgsList = @("/nologo", "/noconfig", "/target:library", "/filealign:512", "/optimize+", "/out:$Out", "/reference:$CoreOut") + $Refs + @(
        (Join-Path $ModDir ("m_" + $mod + ".cs"))
    )
    & $Csc @ArgsList
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

foreach ($mod in $PostExModules) {
    $Out = Join-Path $OutDir ("relay_m_" + $mod + ".dll")
    $ArgsList = @("/nologo", "/noconfig", "/target:library", "/filealign:512", "/optimize+", "/out:$Out", "/reference:$CoreOut", "/reference:$CommonOut") + $Refs + @(
        (Join-Path $ModDir ("m_" + $mod + ".cs"))
    )
    if ($mod -eq "bof") { $ArgsList += (Join-Path $Dir "BofLoaderCore.cs") }
    if ($mod -eq "policyprobe") { $ArgsList += (Join-Path $Dir "PolicyProbeCore.cs") }
    & $Csc @ArgsList
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

$sizes = @("core=" + (Get-Item $CoreOut).Length, "common=" + (Get-Item $CommonOut).Length)
foreach ($f in (Get-ChildItem $OutDir -Filter "relay_m_*.dll" | Sort-Object Name)) {
    $sizes += ($f.BaseName.Substring(8) + "=" + $f.Length)
}
Write-Host ("built " + ($sizes -join " "))
