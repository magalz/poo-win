# E2E for the Windows app's Install command-line tool action.
# Run in a clean interactive Windows 11 session (VM recommended) with no Poo CLI on PATH.
param(
    [Parameter(Mandatory = $true)][string]$AppExe,
    [string]$ReportPath = ''
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$appExe = (Resolve-Path $AppExe).Path
$cliExe = Join-Path (Split-Path $appExe -Parent) 'bin\poo.exe'
$targetBin = Split-Path $cliExe -Parent
if (-not (Test-Path -LiteralPath $cliExe -PathType Leaf)) { throw "bundled CLI not found: $cliExe" }
$ascii = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($appExe))
if (-not $ascii.Contains('/assets/index-')) { throw "not a production-embedded app build (dev build?): $appExe; use 'pnpm tauri build --debug --no-bundle'" }
if (Get-Process poo-app -ErrorAction SilentlyContinue) { throw 'poo-app is already running; run this in a clean session/VM' }
$reg = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
$hadPath = $reg.GetValueNames() -contains 'Path'
$oldPath = if ($hadPath) { $reg.GetValue('Path', $null, 'DoNotExpandEnvironmentNames') } else { $null }
$oldKind = if ($hadPath) { $reg.GetValueKind('Path') } else { $null }
$root = Join-Path $env:TEMP ("poo-terminal-e2e-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
$sandbox = Join-Path $root 'sandbox'
$report = if ($ReportPath) { $ReportPath } else { Join-Path $root 'report.json' }
$result = [ordered]@{ timestamp = (Get-Date).ToUniversalTime().ToString('o'); app = $appExe; cli = $cliExe; passed = $false }
$p = $null
Add-Type -Namespace PooEnv -Name Native -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)]
public static extern System.IntPtr SendMessageTimeout(System.IntPtr hWnd, uint Msg, System.UIntPtr wParam, string lParam, uint fuFlags, uint uTimeout, out System.UIntPtr lpdwResult);
'@
function Send-EnvironmentChange {
    $res = [UIntPtr]::Zero
    [void][PooEnv.Native]::SendMessageTimeout([IntPtr]0xFFFF, 0x001A, [UIntPtr]::Zero, 'Environment', 0x0002, 5000, [ref]$res)
}
try {
    $userPath = if ($hadPath) { "$oldPath" } else { '' }
    $entries = @($userPath -split ';' | Where-Object { $_.Trim() -ne '' })
    if ($entries | Where-Object { $_ -like '*Programs\Poo*' -or $_ -like '*\poo-cli\*' }) { throw 'user PATH already contains a Poo entry; use a clean VM/profile' }
    $env:PATH = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + $userPath
    if (Get-Command poo -ErrorAction SilentlyContinue) { throw "poo is already on PATH; use a clean VM/profile" }

    $env:USERPROFILE = Join-Path $root 'home'; $env:HOME = $env:USERPROFILE
    $env:APPDATA = Join-Path $root 'appdata'; $env:LOCALAPPDATA = Join-Path $root 'localappdata'
    $env:POO_HOME = Join-Path $root 'poo-home'; $env:POO_NO_TELEMETRY = '1'; $env:POO_NO_UPDATE_CHECK = '1'
    New-Item -ItemType Directory -Force -Path $env:USERPROFILE, $env:APPDATA, $env:LOCALAPPDATA, $env:POO_HOME, (Join-Path $root 'webview'), $sandbox | Out-Null
    $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $root 'webview'
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--force-renderer-accessibility'

    $setup = & $cliExe setup --done --by 'Poo E2E' --json 2>$null
    if ($LASTEXITCODE -ne 0) { throw "setup failed: $setup" }
    $scan = & $cliExe scan --root $sandbox --json 2>$null
    if ($LASTEXITCODE -ne 0) { throw "scan failed: $scan" }
    $reportFile = Join-Path $env:POO_HOME 'state\report.json'
    if (-not (Test-Path -LiteralPath $reportFile)) { throw "seeded report missing: $reportFile" }

    $p = Start-Process -FilePath $appExe -WorkingDirectory (Split-Path $appExe -Parent) -PassThru
    $deadline = (Get-Date).AddSeconds(30)
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 300
        $p.Refresh()
        if ($p.HasExited) { throw "app exited with $($p.ExitCode)" }
        if ($p.MainWindowHandle -ne [IntPtr]::Zero) { break }
    }
    if ($p.MainWindowHandle -eq [IntPtr]::Zero) { throw 'app window did not appear' }
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
    $AE = [System.Windows.Automation.AutomationElement]; $TS = [System.Windows.Automation.TreeScope]
    $cond = New-Object System.Windows.Automation.PropertyCondition($AE::ProcessIdProperty, $p.Id)
    $window = $null
    $deadline = (Get-Date).AddSeconds(20)
    while ((Get-Date) -lt $deadline -and -not $window) {
        $window = $AE::RootElement.FindFirst($TS::Children, $cond)
        if (-not $window) { Start-Sleep -Milliseconds 300 }
    }
    if (-not $window) { throw 'UIA window not found' }
    function Find-ByIdOrName([string]$id, [string[]]$names, [int]$seconds = 20) {
        $end = (Get-Date).AddSeconds($seconds)
        while ((Get-Date) -lt $end) {
            $b = $window.FindFirst($TS::Descendants, (New-Object System.Windows.Automation.PropertyCondition($AE::AutomationIdProperty, $id)))
            if ($b) { return $b }
            foreach ($n in $names) {
                $b = $window.FindFirst($TS::Descendants, (New-Object System.Windows.Automation.PropertyCondition($AE::NameProperty, $n)))
                if ($b) { return $b }
            }
            if ($p.HasExited) { throw "app exited with $($p.ExitCode)" }
            $buttons = @($window.FindAll($TS::Descendants, (New-Object System.Windows.Automation.PropertyCondition($AE::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button))) | ForEach-Object { $_.Current.Name } | Where-Object { $_ })
            if ($buttons -contains 'Atualizar' -or $buttons -contains 'Refresh') { throw "app frontend did not load (WebView2 error page); buttons: $($buttons -join ', ')" }
            if ($buttons -contains 'Pular configuração' -or $buttons -contains 'Skip setup') { throw "onboarding is showing; seeded setup/report was not picked up" }
            Start-Sleep -Milliseconds 300
        }
        throw "UIA element not found: $id ($($names -join '/'))"
    }
    function Invoke-El($el) {
        $pat = $null
        if ($el.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pat)) { $pat.Invoke(); return }
        throw "element has no InvokePattern: $($el.Current.Name)"
    }
    $settings = Find-ByIdOrName 'nav-settings' @('Settings', 'Configurações') 30
    Invoke-El $settings
    $install = Find-ByIdOrName 'terminal-cli-install' @('Install command-line tool', 'Instalar ferramenta de linha de comando') 20
    Invoke-El $install

    $end = (Get-Date).AddSeconds(15)
    while ((Get-Date) -lt $end) {
        Start-Sleep -Milliseconds 300
        $now = [Environment]::GetEnvironmentVariable('Path', 'User')
        $matches = @("$now" -split ';' | Where-Object { $_.Trim().Trim('"').TrimEnd('\') -ieq $targetBin.TrimEnd('\') })
        if ($matches.Count -eq 1) { break }
    }
    $newPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if ("$newPath".Contains('\\?\')) { throw "PATH entry kept a verbatim prefix: $newPath" }
    $hits = @("$newPath" -split ';' | Where-Object { $_.Trim().Trim('"').TrimEnd('\') -ieq $targetBin.TrimEnd('\') })
    if ($hits.Count -ne 1) { throw "expected exactly one PATH entry for $targetBin, found $($hits.Count): $newPath" }

    $env:PATH = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + $newPath
    $found = Get-Command poo -ErrorAction SilentlyContinue
    if (-not $found -or ($found.Source -ine $cliExe)) { throw "poo on PATH resolves to '$($found.Source)' instead of '$cliExe'" }
    $ver = (& cmd /c 'poo --version' 2>&1 | Out-String).Trim()
    if ($LASTEXITCODE -ne 0 -or $ver -notmatch '^poo\s+\S+') { throw "poo --version failed: $ver" }
    $result.pooVersion = $ver
    $result.passed = $true
} catch {
    $result.error = $_.Exception.Message
    throw
} finally {
    if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
    if ($hadPath) { $reg.SetValue('Path', $oldPath, $oldKind) } else { $reg.DeleteValue('Path', $false) }
    $reg.Close()
    Send-EnvironmentChange
    $result | ConvertTo-Json | Set-Content -LiteralPath $report -Encoding UTF8
    if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue }
}
"E2E PASS: $report"
