# poo installer for Windows x64: irm https://poo.morajabi.com/install.ps1 | iex
#   POO_INSTALL_DIR   where poo.exe goes (default %LOCALAPPDATA%\Programs\poo-cli\bin)
#   POO_RELEASES_URL  latest.json URL (default: GitHub latest release)
#   POO_WINDOWS_SIGNER_SHA1  optional expected Authenticode signer thumbprint (SHA-1)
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

function Get-PooVersion([string]$path) {
    if (-not (Test-Path -LiteralPath $path)) { return $null }
    try {
        $out = & $path --version 2>$null
        $code = $LASTEXITCODE
    } catch {
        return $null
    }
    if ($code -ne 0) { return $null }
    $line = (($out | Out-String).Trim())
    if ($line -match '^poo\s+(\S+)$') { return $Matches[1] }
    return $null
}

function Assert-Signature([string]$path) {
    $sig = Get-AuthenticodeSignature -FilePath $path
    if (-not $sig -or $sig.Status -ne 'Valid' -or -not $sig.SignerCertificate) {
        $status = if ($sig) { $sig.Status } else { 'missing signature' }
        Fail "the downloaded poo.exe is not signed by a trusted publisher ($status)"
    }
    if ($env:POO_WINDOWS_SIGNER_SHA1) {
        $want = ($env:POO_WINDOWS_SIGNER_SHA1 -replace '[\s:]', '').ToUpperInvariant()
        $got = $sig.SignerCertificate.Thumbprint.ToUpperInvariant()
        if ($got -ne $want) {
            Fail "the downloaded poo.exe is signed by $got, expected $want"
        }
    }
}

$arch = $env:PROCESSOR_ARCHITECTURE
if ($arch -ne 'AMD64') { Fail "unsupported CPU architecture $arch (the Windows build is x64 only)" }

try {
    $index = Invoke-RestMethod -Uri $manifest -UseBasicParsing
} catch {
    Fail "could not download $manifest (offline, or a proxy in the way?)"
}
$version = if ($index.PSObject.Properties['version']) { [string]$index.version } else { '' }
if (-not $version) { Fail "release manifest at $manifest has no version" }
$assets = if ($index.PSObject.Properties['assets']) { $index.assets } else { $null }
$sums = if ($index.PSObject.Properties['sha256']) { $index.sha256 } else { $null }
$url = if ($assets -and $assets.PSObject.Properties[$key]) { [string]$assets.$key } else { $null }
$sum = if ($sums -and $sums.PSObject.Properties[$key]) { [string]$sums.$key } else { $null }
if (-not $url -or -not $sum) {
    Fail "no signed x64 Windows build in release $version"
}

New-Item -ItemType Directory -Force -Path $dir | Out-Null
$target = Join-Path $dir 'poo.exe'
if (-not (Test-Path -LiteralPath $target)) {
    $salvage = Get-ChildItem -LiteralPath $dir -Filter '.poo.old.*.exe' -File -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if ($salvage) {
        try { Move-Item -LiteralPath $salvage.FullName -Destination $target -Force } catch { }
    }
}
if (Test-Path -LiteralPath $target) {
    Get-ChildItem -LiteralPath $dir -Filter '.poo.old.*.exe' -File -ErrorAction SilentlyContinue |
        Remove-Item -Force -ErrorAction SilentlyContinue
}
Get-ChildItem -LiteralPath $dir -Filter '.poo.new.*.exe' -File -ErrorAction SilentlyContinue |
    Remove-Item -Force -ErrorAction SilentlyContinue

$old = Get-PooVersion $target
if (-not $old) { Write-Host "Installing poo $version ($key)" }
elseif ($old -eq $version) { Write-Host "Reinstalling poo $version ($key)" }
else { Write-Host "Updating poo $old -> $version ($key)" }

$tmp = Join-Path ([IO.Path]::GetTempPath()) ("poo-install-" + [guid]::NewGuid().ToString('N'))
$new = Join-Path $dir ('.poo.new.' + $PID + '.exe')
$aside = Join-Path $dir ('.poo.old.' + $PID + '.exe')
$movedOld = $false
$replaced = $false
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
try {
    $zip = Join-Path $tmp 'poo.zip'
    Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing
    $got = (Get-FileHash -Algorithm SHA256 -Path $zip).Hash.ToLowerInvariant()
    if ($got -ne $sum.ToLowerInvariant()) { Fail "checksum mismatch (expected $sum, got $got)" }
    Expand-Archive -Path $zip -DestinationPath $tmp -Force
    $bin = Get-ChildItem -Path $tmp -Recurse -Filter 'poo.exe' -File | Select-Object -First 1
    if (-not $bin) { Fail 'archive has no poo.exe' }
    Assert-Signature $bin.FullName
    $newVersion = Get-PooVersion $bin.FullName
    if ($newVersion -ne $version) {
        Fail "downloaded poo reports version '$newVersion', expected '$version'"
    }
    Copy-Item -Path $bin.FullName -Destination $new -Force
    if (Test-Path -LiteralPath $target) {
        try {
            Move-Item -LiteralPath $target -Destination $aside -Force
            $movedOld = $true
        } catch {
            Fail "could not move the running poo aside ($target is in use); close poo watch/MCP servers and run the installer again"
        }
    }
    try {
        Move-Item -LiteralPath $new -Destination $target -Force
        $replaced = $true
    } catch {
        $replaceError = $_.Exception.Message
        if ($movedOld) {
            $restored = $false
            try {
                Move-Item -LiteralPath $aside -Destination $target -Force
                $restored = $true
            } catch {
                $restored = $false
            }
            if (-not $restored) {
                Fail "could not replace $target ($replaceError) and could not restore the previous binary. The previous binary is at $aside; move it back to $target manually."
            }
            Remove-Item -LiteralPath $new -Force -ErrorAction SilentlyContinue
            Fail "could not write $target ($replaceError); the previous binary was restored"
        }
        Remove-Item -LiteralPath $new -Force -ErrorAction SilentlyContinue
        Fail "could not write $target ($replaceError)"
    }
    $check = Get-PooVersion $target
    if ($check -ne $version) {
        $why = "the installed poo reports version '$check', expected '$version'"
        Remove-Item -LiteralPath $target -Force -ErrorAction SilentlyContinue
        if ($movedOld) {
            $restored = $false
            try {
                Move-Item -LiteralPath $aside -Destination $target -Force
                $restored = $true
            } catch {
                $restored = $false
            }
            if (-not $restored) {
                Fail "$why, and the previous binary could not be restored; it is at $aside"
            }
            Fail "$why; the previous binary was restored"
        }
        Fail $why
    }
    if ($movedOld) {
        try {
            Remove-Item -LiteralPath $aside -Force
        } catch {
            Write-Host "Note: the previous binary is still in use and stays at $aside; the next install removes it."
        }
    }
    Write-Host "Installed $target"
} finally {
    Remove-Item -Path $tmp -Recurse -Force -ErrorAction SilentlyContinue
    if (-not $replaced) {
        Remove-Item -LiteralPath $new -Force -ErrorAction SilentlyContinue
    }
}

$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if (-not $userPath) { $userPath = '' }
$parts = @($userPath -split ';' | Where-Object { $_ -ne '' })
if (-not ($parts | Where-Object { $_.TrimEnd('\') -ieq $dir.TrimEnd('\') })) {
    $newPath = (($parts + $dir) -join ';')
    [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
    Write-Host ''
    Write-Host "$dir was added to your user PATH. Open a new terminal to use poo."
}
$first = Get-Command poo -ErrorAction SilentlyContinue
$targetPath = Join-Path $dir 'poo.exe'
if ($first -and $first.Source -and ($first.Source -ine $targetPath)) {
    Write-Host ''
    Write-Host "Note: $($first.Source) comes first on PATH, so 'poo' runs that copy."
}

Write-Host ''
Write-Host 'Next:'
Write-Host '  poo                           look around (interactive)'
Write-Host '  poo setup                     choose your dev folders'
Write-Host '  poo integration install all   skill + MCP for Claude Code, Codex, Cursor...'
Write-Host ''
Write-Host 'poo updates itself once a day in the background (off: poo config set updates.auto false).'
