# Removes only the PATH entry the Windows app added for its bundled CLI.
$ErrorActionPreference = 'SilentlyContinue'
function Normalize-Entry([string]$value) {
    $text = $value.Trim().Trim('"')
    if ($text.StartsWith('\?\UNC\')) { $text = '\' + $text.Substring(8) }
    elseif ($text.StartsWith('\?\')) { $text = $text.Substring(4) }
    return $text.TrimEnd('\').ToLowerInvariant()
}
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
    }
} finally {
    $key.Close()
}
exit 0
