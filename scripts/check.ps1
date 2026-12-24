# Run with PowerShell 7 from a Windows x64 MSVC checkout.
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
function Assert-Success {
    if ($LASTEXITCODE -ne 0) { throw "Command failed ($LASTEXITCODE)" }
}
function Assert-Digest($file, $hash) {
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $file).Hash -ne $hash) {
        throw "Checksum mismatch for $file"
    }
}
Assert-Digest assets/vad.onnx f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31
if (Test-Path .git) {
    node scripts/check-docs.mjs
    Assert-Success
}
Get-ChildItem web/*.js | ForEach-Object {
    node --check $_.FullName
    Assert-Success
}
$env:CARGO_TARGET_DIR = "$PWD/target"
$bin = "$PWD/target/release"
New-Item -ItemType Directory -Force -Path $bin | Out-Null
$zip = "$PWD/target/onnxruntime-1.32.0.zip"
$base = 'onnxruntime-win-x64-1.32.0'
if (!(Test-Path $zip)) {
    Invoke-WebRequest "https://github.com/microsoft/onnxruntime/releases/download/v1.32.0/$base.zip" -OutFile "$zip.part"
    Move-Item -LiteralPath "$zip.part" -Destination $zip
}
Assert-Digest $zip aaa1d04fcf86bd31e84b90bc0cbde80e632bd0720dcc5d8ba05c4fe45c09d127
$archive = [IO.Compression.ZipFile]::OpenRead($zip)
try {
    foreach ($file in 'lib/onnxruntime.dll','lib/onnxruntime_providers_shared.dll','LICENSE','ThirdPartyNotices.txt') {
        $name = if ($file.StartsWith('lib/')) { Split-Path $file -Leaf } else { "ONNX-$file" }
        [IO.Compression.ZipFileExtensions]::ExtractToFile($archive.GetEntry("$base/$file"), "$bin/$name", $true)
    }
} finally { $archive.Dispose() }
cargo fmt --check
Assert-Success
cargo clippy --release --locked --all-targets -- -D warnings
Assert-Success
cargo test --release --locked
Assert-Success
cargo build --release --locked
Assert-Success
$env:WEBVIEW2_USER_DATA_FOLDER = "$PWD/target/test-webview"
$report = "$bin/selftest.txt"
Set-Content $report 'pending'
& "$bin/talky.exe" --self-test | Out-Null
Assert-Success
$result = Get-Content $report -Raw
if ($result -notlike 'OK *') { throw $result }
Write-Output $result
