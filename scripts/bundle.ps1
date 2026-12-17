# Builds dist\Transcriber, a folder with the app, and dist\Transcriber-windows.zip.
# With $env:FEATURES = "vulkan" the models run on the GPU; that needs the Vulkan SDK to build.
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
$features = @()
if ($env:FEATURES) { $features = @("--features", $env:FEATURES) }
cargo build --release -p transcriber @features
if ($LASTEXITCODE) { exit $LASTEXITCODE }
cargo build --release -p transcriber-api --bin transcriber-mcp
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$app = "dist\Transcriber"
if (Test-Path $app) { Remove-Item -Recurse -Force $app }
New-Item -ItemType Directory -Force $app | Out-Null
Copy-Item target\release\transcriber.exe "$app\Transcriber.exe"
Copy-Item target\release\transcriber-mcp.exe "$app\transcriber-mcp.exe"
# libraries the engine may have been built as, such as those of a GPU backend
Get-ChildItem target\release\*.dll -ErrorAction SilentlyContinue | Copy-Item -Destination $app
Copy-Item -Recurse extension "$app\extension"
Copy-Item NOTICE, LICENSE $app
$zip = "dist\Transcriber-windows.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $app -DestinationPath $zip
Write-Output (Resolve-Path $app).Path
