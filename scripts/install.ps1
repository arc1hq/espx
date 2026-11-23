<#
Install espx on Windows.

  irm https://www.espx.dev/install.ps1 | iex                                 the espx command
  & ([scriptblock]::Create((irm https://www.espx.dev/install.ps1))) -Desktop the command and the app

  $env:ESPX_VERSION   install that version instead of the latest
  $env:ESPX_BASE_URL  download from another server
  $env:ESPX_HOME      where the command goes (~\.espx by default)
#>
param([switch]$Desktop, [switch]$NoPath)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$base = if ($env:ESPX_BASE_URL) { $env:ESPX_BASE_URL.TrimEnd('/') } else { 'https://www.espx.dev' }
$espxHome = if ($env:ESPX_HOME) { $env:ESPX_HOME } else { Join-Path $env:USERPROFILE '.espx' }
$target = 'x86_64-pc-windows-msvc'
$system = Join-Path $env:SystemRoot 'System32'
$work = Join-Path ([IO.Path]::GetTempPath()) "espx-install-$PID"

function Write-Step($text) { Write-Host "=> $text" -ForegroundColor Cyan }
function Write-Done($text) { Write-Host "ok $text" -ForegroundColor Green }

function Read-Field($body, $name) {
    foreach ($line in ($body -split "`n")) {
        $key, $value = $line -split '=', 2
        if ($key.Trim() -eq $name) { return $value.Trim() }
    }
}

function Resolve-Release($product, $format) {
    $endpoint = if ($env:ESPX_VERSION) { "releases/$($env:ESPX_VERSION.TrimStart('v')).txt" } else { 'latest.txt' }
    $url = "$base/v1/${endpoint}?product=$product&target=$target&format=$format"
    $body = (& "$system\curl.exe" -sSL --max-time 30 $url) -join "`n"
    if ($LASTEXITCODE -ne 0) { throw "could not reach $base" }
    $problem = Read-Field $body 'error'
    if ($problem) { throw $problem }
    $release = @{}
    foreach ($name in 'version', 'file', 'sha256', 'url') {
        $release[$name] = Read-Field $body $name
        if (-not $release[$name]) { throw "$base did not name the $name of the $product" }
    }
    $release
}

function Get-Release($release) {
    $name = [IO.Path]::GetFileName($release.file)
    $file = Join-Path $work $name
    Write-Step "downloading $name"
    & "$system\curl.exe" -fsSL --retry 2 --max-time 600 -o $file $release.url
    if ($LASTEXITCODE -ne 0) { throw "could not download $($release.url)" }
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $file).Hash
    if ($actual -ne $release.sha256) { throw "$name does not match its SHA-256; nothing was installed" }
    $file
}

function Expand-Release($file, $into) {
    New-Item -ItemType Directory -Force -Path $into | Out-Null
    & "$system\tar.exe" -xf $file -C $into
    if ($LASTEXITCODE -ne 0) { throw "could not unpack $file" }
}

function Install-File($from, $to) {
    New-Item -ItemType Directory -Force -Path (Split-Path $to) | Out-Null
    if (Test-Path -LiteralPath $to) {
        $aside = "$to.espx-old-$PID"
        Move-Item -LiteralPath $to -Destination $aside -Force
        Move-Item -LiteralPath $from -Destination $to
        Remove-Item -LiteralPath $aside -Force -ErrorAction SilentlyContinue
    } else {
        Move-Item -LiteralPath $from -Destination $to
    }
}

function Add-ToPath($folder) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
    try {
        $path = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
        $entries = $path -split ';' | Where-Object { $_ }
        if ($entries -contains $folder) { return $false }
        $key.SetValue('Path', (@($folder) + $entries) -join ';', 'ExpandString')
    } finally {
        $key.Close()
    }
    [Environment]::SetEnvironmentVariable('ESPX_PATH_REFRESH', $null, 'User')
    $true
}

if (-not [Environment]::Is64BitOperatingSystem) { throw 'espx is built for 64-bit Windows only' }
New-Item -ItemType Directory -Force -Path $work | Out-Null
try {
    $cli = Resolve-Release 'cli' 'tar.gz'
    $bin = Join-Path $espxHome 'bin'
    $unpacked = Join-Path $work 'cli'
    Expand-Release (Get-Release $cli) $unpacked
    Install-File (Join-Path $unpacked 'espx.exe') (Join-Path $bin 'espx.exe')
    Write-Done "espx $($cli.version) in $bin"
    if ($Desktop) {
        $app = Resolve-Release 'desktop' 'zip'
        $folder = Join-Path $env:LOCALAPPDATA 'Programs\espx'
        $unpacked = Join-Path $work 'desktop'
        Expand-Release (Get-Release $app) $unpacked
        foreach ($name in 'espx.exe', 'espx-app.txt', 'espx-desktop.exe') {
            Install-File (Join-Path $unpacked "espx\$name") (Join-Path $folder $name)
        }
        $programs = [Environment]::GetFolderPath('Programs')
        $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path $programs 'espx.lnk'))
        $shortcut.TargetPath = Join-Path $folder 'espx-desktop.exe'
        $shortcut.Save()
        Write-Done "the espx app $($app.version) in $folder, and in the Start menu"
    }
    if (-not $NoPath -and (Add-ToPath $bin)) {
        Write-Done "added $bin to your PATH; open a new terminal to use espx"
    }
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
