param(
  [Parameter(Mandatory = $true)]
  [string]$Path
)

$ErrorActionPreference = 'Stop'
if (-not $env:POO_WINDOWS_SIGNER_SHA1) {
  throw 'POO_WINDOWS_SIGNER_SHA1 is not set; import the signing certificate before bundling'
}
$signtool = Get-ChildItem 'C:\Program Files (x86)\Windows Kits\10\bin' -Recurse -Filter signtool.exe |
  Where-Object { $_.FullName -match 'x64\\signtool\.exe$' } |
  Sort-Object FullName -Descending |
  Select-Object -First 1
if (-not $signtool) {
  throw 'signtool.exe was not found in the Windows SDK'
}
$target = (Resolve-Path -LiteralPath $Path).Path
& $signtool.FullName sign /fd SHA256 /sha1 $env:POO_WINDOWS_SIGNER_SHA1 /tr http://timestamp.digicert.com /td SHA256 $target
if ($LASTEXITCODE -ne 0) {
  throw "signtool failed on $target"
}
$sig = Get-AuthenticodeSignature -FilePath $target
if (-not $sig -or $sig.Status -ne 'Valid' -or -not $sig.SignerCertificate) {
  throw "signed $target did not verify: $(if ($sig) { $sig.Status } else { 'missing signature' })"
}
if ($sig.SignerCertificate.Thumbprint -ine $env:POO_WINDOWS_SIGNER_SHA1) {
  throw "signed $target does not match the pinned signer thumbprint"
}
if ($env:POO_SIGN_LOG) {
  Add-Content -LiteralPath $env:POO_SIGN_LOG -Value $target
}
