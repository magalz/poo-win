# Smoke acceptance for a clean Windows 11 x64 virtual machine.
# Run from an elevated-free, signed-in user session with a fresh profile.
#   pwsh -NoProfile -File scripts/windows-vm-acceptance.ps1 -InstallerPath C:\path\Poo_0.1.0_x64-setup.exe
param(
    [Parameter(Mandatory = $true)][string]$InstallerPath,
    [string]$ReportPath = '',
    [switch]$AllowUnsigned,
    [switch]$TestScheduler,
    [switch]$CleanInstallFolder
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$script:Results = [System.Collections.Generic.List[object]]::new()
$script:Failed = $false
function Step([string]$Name, [scriptblock]$Body) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    try {
        $detail = & $Body
        $script:Results.Add([pscustomobject]@{ name = $Name; ok = $true; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 1); detail = "$detail" })
        Write-Host ("PASS {0} ({1}s)" -f $Name, [math]::Round($sw.Elapsed.TotalSeconds, 1))
    } catch {
        $script:Failed = $true
        $msg = $_.Exception.Message
        $script:Results.Add([pscustomobject]@{ name = $Name; ok = $false; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 1); detail = $msg })
        Write-Host ("FAIL {0}: {1}" -f $Name, $msg)
    }
}
function Assert([bool]$Condition, [string]$Message) { if (-not $Condition) { throw $Message } }
function Invoke-PooJson([string]$Exe, [string[]]$Arguments) {
    $raw = & $Exe @Arguments 2>$null
    $code = $LASTEXITCODE
    $text = ($raw | Out-String).Trim()
    $parsed = $null
    if ($text) { try { $parsed = $text | ConvertFrom-Json } catch { } }
    [pscustomobject]@{ code = $code; text = $text; json = $parsed }
}

if (-not $ReportPath) {
    $ReportPath = Join-Path $env:TEMP ("poo-windows-acceptance-{0}.json" -f [guid]::NewGuid().ToString('N').Substring(0, 8))
}
$installDir = Join-Path $env:LOCALAPPDATA 'Programs\Poo'
$appExe = Join-Path $installDir 'poo-app.exe'
$cli = Join-Path $installDir 'bin\poo.exe'
$tmp = Join-Path $env:TEMP ("poo-acceptance-{0}" -f [guid]::NewGuid().ToString('N').Substring(0, 8))
$oldEnv = @{}
$envNames = 'HOME', 'USERPROFILE', 'APPDATA', 'LOCALAPPDATA', 'POO_HOME', 'POO_STATE_DIR', 'POO_CONFIG_DIR', 'POO_CANCEL_FILE', 'POO_NO_TELEMETRY', 'POO_NO_UPDATE_CHECK'
foreach ($n in $envNames) { $oldEnv[$n] = [Environment]::GetEnvironmentVariable($n, 'Process') }

function Restore-Env {
    foreach ($n in $envNames) {
        if ($null -eq $oldEnv[$n]) { Remove-Item -Path "Env:$n" -ErrorAction SilentlyContinue }
        else { Set-Item -Path "Env:$n" -Value $oldEnv[$n] }
    }
}

$version = ''
Step 'prerequisites' {
    Assert ([Environment]::Is64BitOperatingSystem) '64-bit Windows is required'
    $os = [Environment]::OSVersion.Version
    Assert ($os.Build -ge 22000) "Windows 11 (build 22000+) is required; found $os"
    Assert (Test-Path -LiteralPath $InstallerPath -PathType Leaf) "installer not found: $InstallerPath"
    $leaf = Split-Path $InstallerPath -Leaf
    if ($leaf -match '^Poo_(?<v>\d+\.\d+\.\d+)_x64-setup') { $script:version = $Matches['v'] }
    if (-not (Test-Path -LiteralPath $installDir)) { New-Item -ItemType Directory -Force -Path $installDir | Out-Null; Remove-Item $installDir -Force }
    Assert (-not (Test-Path -LiteralPath $appExe)) "Poo is already installed in $installDir; run this on a clean VM profile"
    $sig = Get-AuthenticodeSignature -FilePath $InstallerPath
    if (-not $AllowUnsigned) { Assert ($sig.Status -eq 'Valid') "installer Authenticode status is $($sig.Status); pass -AllowUnsigned for a preview build" }
    "installer=$leaf version=$($script:version) signature=$($sig.Status)"
}

Step 'silent per-user install' {
    $p = Start-Process -FilePath $InstallerPath -ArgumentList '/S' -Wait -PassThru
    Assert ($p.ExitCode -eq 0) "installer exited $($p.ExitCode)"
    Assert (Test-Path -LiteralPath $appExe) "missing $appExe"
    Assert (Test-Path -LiteralPath $cli) "missing bundled CLI $cli"
    Assert (Test-Path -LiteralPath (Join-Path $installDir 'uninstall.exe')) 'missing uninstall.exe'
    Assert ((Test-Path -LiteralPath (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Poo\Poo.lnk')) -or (Test-Path -LiteralPath (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Poo.lnk'))) 'Start Menu shortcut missing'
    $v = (& $cli --version | Out-String).Trim()
    if ($script:version) { Assert ($v -eq "poo $($script:version)") "CLI version '$v' does not match installer version $($script:version)" }
    "app=$appExe cli=$v"
}

Step 'bundled CLI in an isolated profile' {
    $sb = Join-Path $tmp 'sandbox\proj'
    $target = Join-Path $sb 'target'
    New-Item -ItemType Directory -Force -Path (Join-Path $target 'debug') | Out-Null
    Set-Content -LiteralPath (Join-Path $sb 'Cargo.toml') -Value '[package]' -Encoding ASCII
    Set-Content -LiteralPath (Join-Path $target '.rustc_info.json') -Value '{}' -Encoding ASCII
    [IO.File]::WriteAllBytes((Join-Path $target 'debug\big.bin'), (New-Object byte[] 2000000))
    $old = (Get-Date).AddDays(-30)
    Get-ChildItem -LiteralPath $sb -Recurse -Force | ForEach-Object { $_.LastWriteTime = $old }
    $homeDir = Join-Path $tmp 'home'; $appDir = Join-Path $tmp 'appdata'; $localDir = Join-Path $tmp 'localappdata'; $pooHome = Join-Path $tmp 'poo-home'
    foreach ($d in @($homeDir, $appDir, $localDir, $pooHome)) { New-Item -ItemType Directory -Force -Path $d | Out-Null }
    $env:USERPROFILE = $homeDir; $env:HOME = $homeDir; $env:APPDATA = $appDir; $env:LOCALAPPDATA = $localDir; $env:POO_HOME = $pooHome
    $env:POO_NO_TELEMETRY = '1'; $env:POO_NO_UPDATE_CHECK = '1'
    Remove-Item Env:POO_STATE_DIR, Env:POO_CONFIG_DIR, Env:POO_CANCEL_FILE -ErrorAction SilentlyContinue

    $doctor = Invoke-PooJson $cli @('doctor', '--json')
    Assert ($doctor.code -eq 0 -and $doctor.json) 'doctor --json failed'
    Assert ($doctor.json.rules -gt 100) "unexpected rule count in doctor: $($doctor.json.rules)"

    $scan = Invoke-PooJson $cli @('scan', '--root', (Join-Path $tmp 'sandbox'), '--json')
    Assert ($scan.code -eq 0) "scan failed: $($scan.text)"
    $ls = Invoke-PooJson $cli @('ls', '--json')
    Assert ($ls.code -eq 0 -and $null -ne $ls.json) "ls failed: $($ls.text)"
    $items = @($ls.json.items)
    Assert ($items.Count -ge 1) "sandbox item was not found by poo: $($ls.text)"
    $item = $items[0]
    Assert ($item.rule -eq 'rust.target') "unexpected rule for sandbox item: $($item.rule)"

    $dry = Invoke-PooJson $cli @('clean', $item.id, '--yes', '--dry-run', '--json')
    Assert ($dry.code -eq 0 -and (Test-Path -LiteralPath $target)) 'dry-run removed the target or failed'

    $real = Invoke-PooJson $cli @('clean', $item.id, '--yes', '--json')
    Assert ($real.code -eq 0) 'real clean failed'
    Assert ($real.json.cleaned -eq 1) "clean did not clean one item: $($real.json.cleaned)"
    Assert (-not (Test-Path -LiteralPath $target)) 'target still exists after clean'
    $gc = Invoke-PooJson $cli @('gc', '--json')
    Assert ($gc.code -eq 0) 'poo gc failed'

    $secondItem = Join-Path $sb 'target'
    New-Item -ItemType Directory -Force -Path (Join-Path $secondItem 'debug') | Out-Null
    Set-Content -LiteralPath (Join-Path $secondItem '.rustc_info.json') -Value '{}' -Encoding ASCII
    [IO.File]::WriteAllBytes((Join-Path $secondItem 'debug\big.bin'), (New-Object byte[] 2000000))
    Get-ChildItem -LiteralPath $secondItem -Recurse -Force | ForEach-Object { $_.LastWriteTime = $old }
    (Get-Item -LiteralPath $secondItem).LastWriteTime = $old
    $scan2 = Invoke-PooJson $cli @('scan', '--root', (Join-Path $tmp 'sandbox'), '--json')
    Assert ($scan2.code -eq 0) "second scan failed: $($scan2.text)"
    $cancel = Join-Path $tmp 'acceptance.cancel'
    Set-Content -LiteralPath $cancel -Value 'stop' -Encoding ASCII
    $env:POO_CANCEL_FILE = $cancel
    $ls2 = Invoke-PooJson $cli @('ls', '--json')
    $items2 = @($ls2.json.items)
    Assert ($items2.Count -ge 1) "cancel test item was not found: $($ls2.text)"
    $cid = $items2[0].id
    $cancelRes = Invoke-PooJson $cli @('clean', $cid, '--yes', '--json')
    Assert ($cancelRes.code -eq 0 -and $cancelRes.json.cancelled -eq $true) "cancel file did not cancel the clean: $($cancelRes.text)"
    Assert (Test-Path -LiteralPath $secondItem) 'cancel file clean touched the item'
    Remove-Item Env:POO_CANCEL_FILE
    Remove-Item -LiteralPath $cancel -Force
    "doctor/scan/ls/clean/gc/cancel ok"
}

Step 'agent integration status' {
    $st = Invoke-PooJson $cli @('integration', 'status', '--json')
    Assert ($st.code -eq 0 -and $null -ne $st.json) 'integration status failed'
    $hk = Invoke-PooJson $cli @('hooks', 'status', '--json')
    Assert ($hk.code -eq 0 -and $null -ne $hk.json) 'hooks status failed'
    'status commands ok'
}

if ($TestScheduler) {
    Step 'Task Scheduler install/uninstall (real profile)' {
        Restore-Env
        $cfgDir = Join-Path $env:APPDATA 'poo'
        $cfgBackup = $null
        if (Test-Path -LiteralPath (Join-Path $cfgDir 'config.toml')) {
            $cfgBackup = Get-Content -LiteralPath (Join-Path $cfgDir 'config.toml') -Raw
        }
        try {
            $add = Invoke-PooJson $cli @('schedule', 'add', 'nightly', '--yes', '--json')
            Assert ($add.code -eq 0) "schedule add failed: $($add.text)"
            $s = Invoke-PooJson $cli @('schedule', 'ls', '--json')
            Assert ($s.code -eq 0 -and $s.json.agent_installed -eq $true) 'scheduler task was not installed'
            $u = Invoke-PooJson $cli @('schedule', 'uninstall', '--json')
            Assert ($u.code -eq 0) "schedule uninstall failed: $($u.text)"
            $s2 = Invoke-PooJson $cli @('schedule', 'ls', '--json')
            Assert ($s2.code -eq 0 -and $s2.json.agent_installed -ne $true) 'scheduler task still installed'
            'Task Scheduler round trip ok'
        } finally {
            $cfg = Join-Path $cfgDir 'config.toml'
            if ($null -ne $cfgBackup) { Set-Content -LiteralPath $cfg -Value $cfgBackup -Encoding UTF8 }
            elseif (Test-Path -LiteralPath $cfg) { Remove-Item -LiteralPath $cfg -Force }
        }
    }
}

Step 'uninstall preserves user config' {
    Restore-Env
    $markerDir = Join-Path $env:APPDATA 'poo'
    New-Item -ItemType Directory -Force -Path $markerDir | Out-Null
    $marker = Join-Path $markerDir 'acceptance-marker.txt'
    Set-Content -LiteralPath $marker -Value 'keep' -Encoding ASCII
    $un = Join-Path $installDir 'uninstall.exe'
    $p = Start-Process -FilePath $un -ArgumentList '/S' -Wait -PassThru
    Assert ($p.ExitCode -eq 0) "uninstaller exited $($p.ExitCode)"
    Assert (-not (Test-Path -LiteralPath $appExe)) 'poo-app.exe still present after uninstall'
    Assert (-not (Test-Path -LiteralPath $cli)) 'bundled poo.exe still present after uninstall'
    Assert (Test-Path -LiteralPath $marker) 'uninstall removed the user config folder'
    Remove-Item -LiteralPath $marker -Force
    'uninstall ok'
}

Restore-Env
if (Test-Path -LiteralPath $tmp) {
    Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
$report = [pscustomobject]@{
    timestamp = (Get-Date).ToUniversalTime().ToString('o')
    installer = $InstallerPath
    version = $script:version
    os = [Environment]::OSVersion.VersionString
    passed = @($script:Results | Where-Object ok).Count
    failed = @($script:Results | Where-Object { -not $_.ok }).Count
    results = $script:Results
}
$report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $ReportPath -Encoding UTF8
Write-Host ("acceptance report: {0} (passed={1} failed={2})" -f $ReportPath, $report.passed, $report.failed)
if ($script:Failed) { exit 1 }
exit 0
