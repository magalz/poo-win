# poo installer for Windows x64: irm https://poo.morajabi.com/install.ps1 | iex
#   POO_INSTALL_DIR   where poo.exe goes (default %LOCALAPPDATA%\Programs\poo-cli\bin)
#   POO_RELEASES_URL  latest.json URL (default: GitHub latest release)
# Installs per user: no administrator rights and no machine-wide PATH changes.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$repo = 'morajabi/poo'
$manifest = if ($env:POO_RELEASES_URL) { $env:POO_RELEASES_URL } else { "https://github.com/$repo/releases/latest/download/latest.json" }
$dir = if ($env:POO_INSTALL_DIR) { $env:POO_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'Programs\poo-cli\bin' }
$key = 'cli-x86_64-pc-windows-msvc'

function Fail([string]$message) {
    Write-Error "poo install: $message" -ErrorAction Continue
    exit 1
}

$arch = $env:PROCESSOR_ARCHITECTURE
if ($arch -ne 'AMD64') { Fail "unsupported CPU architecture $arch (the Windows build is x64 only)" }

try {
    $index = Invoke-RestMethod -Uri $manifest -UseBasicParsing
} catch {
    Fail "could not download $manifest (offline, or a proxy in the way?)"
}
$version = $index.version
$url = $index.assets.$key
$sum = $index.sha256.$key
if (-not $url -or -not $sum) {
    Fail "no signed x64 Windows build in release $version"
}

New-Item -ItemType Directory -Force -Path $dir | Out-Null
$target = Join-Path $dir 'poo.exe'
$old = $null
if (Test-Path $target) {
    $old = (& $target --version 2>$null | Select-Object -First 1) -replace '^poo\s+', ''
}
if (-not $old) { Write-Host "Installing poo $version ($key)" }
elseif ($old -eq $version) { Write-Host "Reinstalling poo $version ($key)" }
else { Write-Host "Updating poo $old -> $version ($key)" }

$tmp = Join-Path ([IO.Path]::GetTempPath()) ("poo-install-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
try {
    $zip = Join-Path $tmp 'poo.zip'
    Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing
    $got = (Get-FileHash -Algorithm SHA256 -Path $zip).Hash.ToLowerInvariant()
    if ($got -ne $sum.ToLowerInvariant()) { Fail "checksum mismatch (expected $sum, got $got)" }
    Expand-Archive -Path $zip -DestinationPath $tmp -Force
    $bin = Get-ChildItem -Path $tmp -Recurse -Filter 'poo.exe' -File | Select-Object -First 1
    if (-not $bin) { Fail 'archive has no poo.exe' }
    $new = Join-Path $dir ('.poo.new.' + $PID + '.exe')
    Copy-Item -Path $bin.FullName -Destination $new -Force
    # A running poo (watch, the MCP server) keeps its old file; swap by rename.
    $aside = Join-Path $dir ('.poo.old.' + $PID + '.exe')
    $movedOld = $false
    if (Test-Path $target) {
        try { Move-Item -Path $target -Destination $aside -Force; $movedOld = $true } catch { }
    }
    try {
        Move-Item -Path $new -Destination $target -Force
    } catch {
        if ($movedOld) { try { Move-Item -Path $aside -Destination $target -Force } catch { } }
        Fail "could not write $target"
    }
    if ($movedOld) { Remove-Item -Path $aside -Force -ErrorAction SilentlyContinue }
    $check = (& $target --version 2>$null | Select-Object -First 1)
    if (-not $check) { Fail "$target does not run on this machine" }
    Write-Host "Installed $target"
} finally {
    Remove-Item -Path $tmp -Recurse -Force -ErrorAction SilentlyContinue
}

$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if (-not $userPath) { $userPath = '' }
$parts = @($userPath -split ';' | Where-Object { $_ -ne '' })
if (-not ($parts | Where-Object { $_.TrimEnd('\') -ieq $dir.TrimEnd('\') })) {
    $newPath = (($parts + $dir) -join ';')
    [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
    Write-Host ''
    Write-Host "$dir was added to your user PATH. Open a new terminal to use poo."
} else {
    $first = Get-Command poo -ErrorAction SilentlyContinue
    if ($first -and ($first.Source -ine (Join-Path $dir 'poo.exe'))) {
        Write-Host ''
        Write-Host "Note: $($first.Source) comes first on PATH, so 'poo' runs that copy."
    }
}

Write-Host ''
Write-Host 'Next:'
Write-Host '  poo                           look around (interactive)'
Write-Host '  poo setup                     choose your dev folders'
Write-Host '  poo integration install all   skill + MCP for Claude Code, Codex, Cursor...'
Write-Host ''
Write-Host 'poo updates itself once a day in the background (off: poo config set updates.auto false).'
