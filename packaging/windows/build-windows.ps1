param(
    [Parameter(Mandatory)][ValidateSet('api', 'workbench')][string]$Product,
    [string]$Version,
    [string]$IsccPath,
    [string]$WebView2BootstrapperPath = $env:GLINT_WEBVIEW2_BOOTSTRAPPER,
    [switch]$Plan
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) { throw 'Build this installer on Windows.' }
# Agent terminals can launch scripts through a verbatim Windows path. Windows
# PowerShell 5.1 providers do not resolve that prefix (even with -LiteralPath).
$scriptDirectory = $PSScriptRoot
if ($scriptDirectory.StartsWith('\\?\UNC\', [StringComparison]::OrdinalIgnoreCase)) {
    $scriptDirectory = '\\' + $scriptDirectory.Substring(8)
} elseif ($scriptDirectory.StartsWith('\\?\', [StringComparison]::Ordinal)) {
    $scriptDirectory = $scriptDirectory.Substring(4)
}
$repo = [IO.Path]::GetFullPath((Join-Path $scriptDirectory '..\..'))
$products = Import-PowerShellDataFile "$scriptDirectory\products.psd1"
$config = $products[$Product]
$package = $config.Package
# Keep the published product identity and version separate from the Cargo binary.
$buildArgs = 'build -p glint-workbench --bin glint-workbench --release --target x86_64-pc-windows-msvc --target-dir target --locked'
if ($Product -eq 'api') { $buildArgs += ' --no-default-features --features edition-api' }
$executable = "$package.exe"
$iconName = "$package-icon.ico"
$manifest = Get-Content "$repo\crates\$package\Cargo.toml" -Raw
$appVersion = [regex]::Match($manifest, '(?m)^version = "([^"]+)"').Groups[1].Value
if (-not $Version) { $Version = $appVersion }
if ($Version -ne $appVersion) { throw "Release version $Version does not match app version $appVersion." }
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw 'Use a stable major.minor.patch version.' }
$stage = Join-Path $repo "target\$($config.BuildDirectory)\stage"
$output = Join-Path $repo "target\$($config.BuildDirectory)\output"
$installer = Join-Path $output "$($config.FilePrefix)-$Version-windows-x64-setup.exe"
$associateMarkdown = if ($config.AssociateMarkdown) { '1' } else { '0' }
$defines = @(
    "/DAppVersion=$Version", "/DStageDir=$stage", "/DOutputDir=$output",
    "/DProductName=$($config.Name)", "/DProductId=$($config.Id)",
    "/DModelId=$($config.ModelId)", "/DExecutable=$executable",
    "/DIconName=$iconName", "/DFilePrefix=$($config.FilePrefix)",
    "/DAssociateMarkdown=$associateMarkdown"
)
if ($Plan) {
    return [pscustomobject]@{
        Product = $Product; Package = $package; Version = $Version
        Name = $config.Name; Id = $config.Id; ModelId = $config.ModelId
        Stage = $stage; Output = $output; Installer = $installer
        Icon = Join-Path $repo $config.Icon; IconName = $iconName
        Executable = $executable; Defines = $defines; BuildArgs = $buildArgs
        Template = Join-Path $scriptDirectory 'setup.iss'
    }
}
. "$scriptDirectory\msvc.ps1"
$vcvars = Get-Vcvars64Path
if (-not $IsccPath) {
    $compiler = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    $candidates = @(
        if ($compiler) { $compiler.Source }
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    )
    $IsccPath = $candidates | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
}
if (-not $IsccPath -or -not (Test-Path -LiteralPath $IsccPath -PathType Leaf)) {
    throw 'Inno Setup compiler not found. Install Inno Setup 6 or pass -IsccPath.'
}
New-Item -ItemType Directory -Force $stage, $output | Out-Null
. "$scriptDirectory\webview2.ps1"
Get-WebView2Bootstrapper -Destination "$stage\MicrosoftEdgeWebview2Setup.exe" -SourcePath $WebView2BootstrapperPath
Push-Location $repo
$previousFlags = $env:RUSTFLAGS
try {
    # Embed the MSVC runtime so users do not need a separate VC++ installer.
    $env:RUSTFLAGS = "$previousFlags -C target-feature=+crt-static".Trim()
    # Initialize PATH and the SDK in the same child shell that runs Cargo.
    # Git Bash and Coreutils can otherwise supply a different link.exe.
    & "$env:SystemRoot\System32\cmd.exe" /d /c "call `"$vcvars`" && cargo $buildArgs"
    if ($LASTEXITCODE -ne 0) { throw 'Windows application build failed.' }
    Copy-Item "$repo\target\x86_64-pc-windows-msvc\release\glint-workbench.exe" (Join-Path $stage $executable)
    Copy-Item (Join-Path $repo $config.Icon) (Join-Path $stage $iconName)
    & $IsccPath @defines "$scriptDirectory\setup.iss"
    if ($LASTEXITCODE -ne 0) { throw 'Installer compilation failed.' }
    if (-not (Test-Path $installer)) { throw 'Installer output is missing.' }
    $hash = (Get-FileHash $installer -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $([IO.Path]::GetFileName($installer))" | Set-Content "$installer.sha256" -Encoding ascii
    Write-Host "Installer: $installer"
} finally {
    $env:RUSTFLAGS = $previousFlags
    Pop-Location
}
