# Removes only the PATH entry the Windows app added for its bundled CLI.
$ErrorActionPreference = 'SilentlyContinue'
Add-Type -Namespace PooEnv -Name Native -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)]
public static extern System.IntPtr SendMessageTimeout(System.IntPtr hWnd, uint Msg, System.UIntPtr wParam, string lParam, uint fuFlags, uint uTimeout, out System.UIntPtr lpdwResult);
'@
function Send-EnvironmentChange {
    $result = [UIntPtr]::Zero
    [void][PooEnv.Native]::SendMessageTimeout([IntPtr]0xFFFF, 0x001A, [UIntPtr]::Zero, 'Environment', 0x0002, 5000, [ref]$result)
}
function Normalize-Entry([string]$value) {
    $text = $value.Trim().Trim('"')
    if ($text.StartsWith('\\?\UNC\')) { $text = '\\' + $text.Substring(8) }
    elseif ($text.StartsWith('\\?\')) { $text = $text.Substring(4) }
    return $text.TrimEnd('\').ToLowerInvariant()
}
$changed = $false
$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
if ($null -eq $key) { exit 0 }
try {
    if (-not ($key.GetValueNames() -contains 'Path')) { exit 0 }
    $raw = $key.GetValue('Path', $null, 'DoNotExpandEnvironmentNames')
    if ($null -eq $raw -or "$raw" -eq '') { exit 0 }
    $kind = $key.GetValueKind('Path')
    $target = Normalize-Entry (Join-Path $env:LOCALAPPDATA 'Programs\Poo\bin')
    $parts = @("$raw" -split ';')
    $kept = @($parts | Where-Object { (Normalize-Entry $_) -ne $target })
    if ($kept.Count -ne $parts.Count) {
        $key.SetValue('Path', ($kept -join ';'), $kind)
        $changed = $true
    }
} finally {
    $key.Close()
}
if ($changed) { Send-EnvironmentChange }
exit 0
