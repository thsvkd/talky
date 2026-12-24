# Run from PowerShell 7 on Windows x64. Scan locally, never upload source.
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
if ((git rev-parse --is-shallow-repository) -ne 'false') {
    throw 'A complete checkout is required for history scanning.'
}

# Fail even if the file was force-added or removed by a later commit.
$files = git -c core.quotepath=false log --all --name-only --format= --no-renames
if ($LASTEXITCODE) { throw 'Cannot enumerate Git history' }
$staged = git -c core.quotepath=false ls-files
if ($LASTEXITCODE) { throw 'Cannot read index' }
$blocked = @($files; $staged) | Sort-Object -Unique | Where-Object {
    $_ -cnotin 'assets/ready.wav','assets/finish.wav' -and
    $_ -match '(^|/)(target|gen|dist|recordings|private|local|node_modules)/|(^|/)(\.env[^/]*|session\.json|credentials\.json|[^/]+\.local\.json|selftest\.txt)$|\.(db[0-9]*(-wal|-shm|-journal)?|sqlite3?(-wal|-shm|-journal)?|dpapi|log|dat|wav|mp3|mp4|m4a|webm|flac|ogg|opus|aac|pem|key|pfx|exe|dll|msi|zip|7z|bak)$'
}
if ($blocked) { throw 'Private or generated files detected. Review git ls-files and git log --all --name-only locally.' }

$tools = "$PWD/target/tools"
New-Item -ItemType Directory -Force -Path $tools | Out-Null
$zip = "$tools/gitleaks_8.30.1_windows_x64.zip"
if (!(Test-Path $zip)) {
    Invoke-WebRequest 'https://github.com/gitleaks/gitleaks/releases/download/v8.30.1/gitleaks_8.30.1_windows_x64.zip' -OutFile "$zip.part"
    Move-Item -LiteralPath "$zip.part" -Destination $zip
}
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne 'd29144deff3a68aa93ced33dddf84b7fdc26070add4aa0f4513094c8332afc4e') {
    throw 'Gitleaks checksum mismatch'
}
$exe = "$tools/gitleaks.exe"
$archive = [IO.Compression.ZipFile]::OpenRead($zip)
try {
    [IO.Compression.ZipFileExtensions]::ExtractToFile($archive.GetEntry('gitleaks.exe'), $exe, $true)
} finally { $archive.Dispose() }
& $exe git --redact --no-banner --log-opts=--all .
if ($LASTEXITCODE) { throw 'History scan failed' }
& $exe git --redact --no-banner --staged .
if ($LASTEXITCODE) { throw 'Index scan failed' }
git diff --cached --check
if ($LASTEXITCODE) { throw 'Staged whitespace check failed' }
