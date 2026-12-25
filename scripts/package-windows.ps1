# Zip the checked Windows build with its DLLs and notices. Run after check.ps1.
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
$version = (Get-Content tauri.conf.json -Raw | ConvertFrom-Json).version
$out = "$PWD/target/dist/Talky"
Remove-Item -Recurse -Force "$PWD/target/dist" -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path "$out/licenses" | Out-Null
Copy-Item target/release/talky.exe, target/release/onnxruntime.dll, target/release/onnxruntime_providers_shared.dll, target/release/ONNX-LICENSE, target/release/ONNX-ThirdPartyNotices.txt, LICENSE, NOTICE.md $out
Copy-Item licenses/Fiber-MIT.txt, assets/LICENSE-Silero, assets/LICENSE-Lucide.txt "$out/licenses"
Copy-Item web/fonts/LICENSE.txt "$out/licenses/Pretendard-OFL.txt"
Compress-Archive -Path $out -DestinationPath "$PWD/target/dist/Talky_${version}_windows_x64.zip"
