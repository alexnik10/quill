# Checks the quill-windows-x86_64 artifact a release run downloaded from an
# "ahead" run, as far as package-windows.yml checks what it built: file names,
# checksums, version, build kind and whether login values are embedded (never
# the values), for the zip and the installer (release.yml).
param(
    [Parameter(Mandatory)][string]$Dir,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][ValidateSet('embedded', 'none')][string]$Credentials
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-common.ps1')

$zip = 'quill-windows-x86_64.zip'
$setup = 'quill-windows-x86_64-setup.exe'
$want = @($zip, "$zip.sha256", $setup, "$setup.sha256") | Sort-Object
$have = @(Get-ChildItem -Recurse -File $Dir | ForEach-Object Name) | Sort-Object
if (($have -join ' ') -ne ($want -join ' ')) { throw "reused artifact: files are $($have -join ', ')" }
foreach ($name in $zip, $setup) {
    $line = (Get-Content -Raw (Join-Path $Dir "$name.sha256")).Trim()
    $sum = (Get-FileHash -Algorithm SHA256 (Join-Path $Dir $name)).Hash
    if ($line -notmatch "^$sum\s+\*?$([regex]::Escape($name))$") { throw "reused artifact: $name does not match its checksum" }
}

$extract = Join-Path ([IO.Path]::GetTempPath()) "quill-reuse-$PID"
Expand-Archive (Join-Path $Dir $zip) $extract
$quill = Join-Path $extract 'quill-windows-x86_64/quill.exe'
$got = Invoke-QuillExe $quill @('--version')
if ($got -ne "Quill $Version") { throw "reused artifact: $zip is '$got', want 'Quill $Version'" }
$info = Invoke-QuillExe $quill @('--build-info')
if ($info -ne 'ui') { throw "reused artifact: $zip is not a UI build: $info" }
$embedded = Invoke-QuillExe $quill @('--embedded-credentials')
Write-Host "embedded credentials: $embedded"
if ($embedded -ne $Credentials) { throw "reused artifact: embedded credentials $embedded, want $Credentials" }

$p = Start-Process -FilePath (Join-Path $Dir $setup) -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-' -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "reused artifact: setup exited with $($p.ExitCode)" }
$app = Join-Path $env:LOCALAPPDATA 'Programs\Quill'
$got = Invoke-QuillExe (Join-Path $app 'quill.exe') @('--version')
if ($got -ne "Quill $Version") { throw "reused artifact: installed --version is '$got'" }
$embedded = Invoke-QuillExe (Join-Path $app 'quill.exe') @('--embedded-credentials')
if ($embedded -ne $Credentials) { throw "reused artifact: installed embedded credentials $embedded, want $Credentials" }
$un = Start-Process -FilePath (Join-Path $app 'unins000.exe') -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait -PassThru
if ($un.ExitCode -ne 0) { throw "reused artifact: uninstall exited with $($un.ExitCode)" }
Write-Host 'release-reuse-check: Windows packages ok'
