# Install the flow CLI and its platform runtime on Windows. Run once:
#   irm https://flow.xqua.dev/install.ps1 | iex
# Later upgrades are `flow upgrade`. No account and no token.
#
# Source of truth. The release workflow publishes this file with the archives;
# edit here, never in a published copy.
$ErrorActionPreference = "Stop"
# Windows PowerShell redraws its progress bar for every block it receives, which
# makes a large download many times slower. Restored below: `iex` runs this
# script in the caller's session.
$oldProgress = $ProgressPreference
$ProgressPreference = "SilentlyContinue"

# Where the releases live. The override exists for tests against a local
# fixture; the published releases are the default.
$releases = if ($env:FLOW_RELEASES_URL) { $env:FLOW_RELEASES_URL } else { "https://github.com/InTacht/flow/releases" }
# The MSVC build, built on a Windows runner.
$hostTag = "windows-x86_64"
$archive = "flow-$hostTag.zip"

# A pinned version names the release directory; otherwise the latest release
# serves the archive.
if ($env:FLOW_VERSION) {
  $pinned = $env:FLOW_VERSION.TrimStart("v")
  $base = "$releases/download/v$pinned"
} else {
  $base = "$releases/latest/download"
}

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) $archive
$unpack = Join-Path ([System.IO.Path]::GetTempPath()) "flow-unpack-$PID"
try {
  try {
    Invoke-WebRequest -Uri "$base/SHA256SUMS" -OutFile "$tmp.sums"
  } catch {
    Invoke-WebRequest -Uri "$base/$archive.sha256" -OutFile "$tmp.sums"
  }
  Write-Host "downloading flow for $hostTag (about 90 MB)"
  Invoke-WebRequest -Uri "$base/$archive" -OutFile $tmp

  $expected = (Get-Content "$tmp.sums" | Where-Object { $_ -match "\s\*?$([regex]::Escape($archive))$" } | ForEach-Object { ($_ -split '\s+')[0] } | Select-Object -First 1)
  if (-not $expected) { Write-Error "SHA256SUMS has no checksum for $archive" }
  $actual = (Get-FileHash -Algorithm SHA256 $tmp).Hash.ToLower()
  if ($actual -ne $expected.ToLower()) {
    Write-Error "checksum mismatch for $archive`n  expected $($expected.ToLower())`n  got      $actual"
  }

  $flowHome = if ($env:FLOW_HOME) { $env:FLOW_HOME } else { Join-Path $env:LOCALAPPDATA "flow" }
  if (Test-Path $unpack) { Remove-Item -Recurse -Force $unpack }
  Expand-Archive -Path $tmp -DestinationPath $unpack -Force
  $extracted = Join-Path $unpack "flow"
  if (-not (Test-Path (Join-Path $extracted "bin\flow.exe")) -or -not (Test-Path (Join-Path $extracted "runtime"))) {
    Write-Error "archive $archive does not contain expected flow\bin\flow.exe and flow\runtime directories"
  }

  New-Item -ItemType Directory -Force -Path $flowHome | Out-Null
  foreach ($sub in @("bin", "runtime")) {
    $target = Join-Path $flowHome $sub
    if (Test-Path $target) { Remove-Item -Recurse -Force $target }
    Move-Item -Path (Join-Path $extracted $sub) -Destination $target
  }

  $binDir = Join-Path $flowHome "bin"
  Write-Host "installed flow $hostTag to $binDir\flow.exe"
  Write-Host ""
  if (($env:Path -split ";") -notcontains $binDir) {
    Write-Host "$binDir is not on your PATH. For this window:"
    Write-Host "  `$env:Path = `"$binDir;`$env:Path`""
    Write-Host "For new windows, add it under Settings, `"Edit environment variables for your account`", Path."
    Write-Host ""
  }
  Write-Host "Start an app:"
  Write-Host "  flow init my-app"
  Write-Host "  flow run my-app"
} finally {
  $ProgressPreference = $oldProgress
  if (Test-Path $tmp) { Remove-Item -Force $tmp }
  if (Test-Path "$tmp.sums") { Remove-Item -Force "$tmp.sums" }
  if (Test-Path $unpack) { Remove-Item -Recurse -Force $unpack }
}
