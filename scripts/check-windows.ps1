# Checks that a folder with the app opens on a Windows with nothing installed: what each program and library needs is
# either in the folder or comes with Windows 10. Building machines have more than that, so the app opening there says nothing.
param([string]$Folder = "dist\Transcriber")
$ErrorActionPreference = "Stop"
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$dumpbin = & $vswhere -latest -products * -find "VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe" | Select-Object -Last 1
if (-not $dumpbin) { throw "dumpbin isn't here: install the Visual Studio Build Tools" }
$here = Get-ChildItem $Folder -File | ForEach-Object { $_.Name.ToLower() }
# these are on the machines that build, put there by something else; DirectML comes with Windows, but an older one
$notWindows = '^(vcruntime|msvcp|vcomp|concrt|vccorlib|mfc|vulkan|directml|onnxruntime|ggml|transcribe)'
# only used if it's there: the engine goes on without it
$optional = @{ "ggml-vulkan.dll" = @("vulkan-1.dll") }
$missing = @()
foreach ($file in Get-ChildItem $Folder -File | Where-Object { $_.Extension -in ".exe", ".dll" }) {
    $out = & $dumpbin /nologo /dependents $file.FullName
    if ($LASTEXITCODE) { throw "dumpbin couldn't read $($file.Name)" }
    $needs = $out | Select-String '^\s+(\S+\.dll)\s*$' | ForEach-Object { $_.Matches[0].Groups[1].Value.ToLower() }
    if (-not $needs) { throw "nothing was read from $($file.Name): this check isn't working" }
    foreach ($need in $needs) {
        if ($need -in $here -or $need -match '^(api|ext)-ms-') { continue }
        if ($optional[$file.Name.ToLower()] -contains $need) { continue }
        if ($need -notmatch $notWindows -and (Test-Path "$env:SystemRoot\System32\$need")) { continue }
        $missing += "$($file.Name) needs $need"
    }
}
if ($missing) {
    $missing | ForEach-Object { Write-Output $_ }
    throw "the app wouldn't open on a Windows with nothing installed"
}
Write-Output "$Folder has all it needs"
