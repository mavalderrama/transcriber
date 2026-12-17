# Builds dist\Transcriber, a folder with the app, and dist\Transcriber-windows.zip.
# With the Vulkan SDK installed the models can also run on the GPU; without it, only on the CPU.
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
$features = @()
if ($env:VULKAN_SDK) { $features = @("--features", "transcriber/vulkan") }
else { Write-Warning "the Vulkan SDK isn't installed: this build won't use the GPU" }
$built = cargo build --release -p transcriber -p transcriber-api --bin transcriber --bin transcriber-mcp @features --message-format=json-render-diagnostics
if ($LASTEXITCODE) { exit $LASTEXITCODE }
# where the engine and ONNX Runtime were built: their libraries are only put next to the app the first time
$built = $built | ForEach-Object { ConvertFrom-Json $_ } | Where-Object { $_.reason -eq "build-script-executed" }
$engine = ($built | Where-Object { $_.package_id -match "transcribe-cpp-sys" }).out_dir
$onnx = ($built | Where-Object { $_.package_id -match "ort-sys" }).linked_paths -replace '^\w+=', ''
$app = "dist\Transcriber"
if (Test-Path $app) { Remove-Item -Recurse -Force $app }
New-Item -ItemType Directory -Force $app | Out-Null
Copy-Item target\release\transcriber.exe "$app\Transcriber.exe"
Copy-Item target\release\transcriber-mcp.exe "$app\transcriber-mcp.exe"
# the engine: one library for each generation of processors, and the GPU's. It takes the ones that suit the computer
Copy-Item "$engine\bin\*.dll" $app
$onnx | Where-Object { $_ -and (Test-Path $_) } | Get-ChildItem -Filter *.dll | Copy-Item -Destination $app
# Visual C++'s own libraries, which a Windows with nothing installed doesn't have
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$runtime = & $vswhere -latest -products * -find "VC\Redist\MSVC\**\x64\Microsoft.VC*.CRT\vcruntime140.dll" |
    Where-Object { $_ -notmatch '\\(onecore|debug_nonredist)\\' } | Select-Object -Last 1
if (-not $runtime) { throw "Visual C++'s redistributable libraries aren't here: install the Visual Studio Build Tools" }
Copy-Item (Join-Path (Split-Path $runtime) "*.dll") $app
Copy-Item -Recurse extension "$app\extension"
Copy-Item NOTICE, LICENSE, scripts\LEEME.txt $app
& scripts\check-windows.ps1 $app
$zip = "dist\Transcriber-windows.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $app -DestinationPath $zip
Write-Output (Resolve-Path $app).Path
