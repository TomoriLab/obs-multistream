# The test installs the actual machine-wide package only on a disposable Actions VM.
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Bundle
)

$ErrorActionPreference = 'Stop'
$arch = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
if (!$IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $arch -notin 'x64', 'arm64' -or $env:RUNNER_ARCH -ne $arch -or ![Environment]::Is64BitProcess) {
    throw 'Installer verification requires a GitHub-hosted Windows x64 or ARM64 runner.'
}
$principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
if (!$principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'An elevated runner is required. This test never requests elevation.'
}

$plugin = Join-Path $env:ProgramData 'obs-studio\plugins\obs-multistream'
$uninstallRoot = Join-Path $env:ProgramFiles 'OBS Multistream'
$uninstaller = Join-Path $uninstallRoot 'unins000.exe'
$registry = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall'
$registration = Join-Path $registry "dev.tomorilab.obs-multistream.${arch}_is1"
$otherArch = if ($arch -eq 'x64') { 'arm64' } else { 'x64' }
$otherRegistration = Join-Path $registry "dev.tomorilab.obs-multistream.${otherArch}_is1"
foreach ($path in $plugin, $uninstallRoot, $registration, $otherRegistration) {
    if (Test-Path -LiteralPath $path) {
        throw "Refusing to modify an existing installation at $path"
    }
}

function Invoke-Setup([string]$Path, [int]$ExpectedExit = 0) {
    $arguments = '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
    $process = Start-Process -FilePath $Path -ArgumentList $arguments -PassThru
    if (!$process.WaitForExit(180000)) {
        throw "$Path did not exit within three minutes"
    }
    if ($process.ExitCode -ne $ExpectedExit) {
        throw "$Path exited with code $($process.ExitCode)"
    }
}

function Get-BundleManifest([string]$Path) {
    $root = (Get-Item -LiteralPath $Path).FullName
    foreach ($file in Get-ChildItem -LiteralPath $root -File -Recurse -Force) {
        $name = [IO.Path]::GetRelativePath($root, $file.FullName)
        $digest = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
        "$digest $name"
    }
}

$expected = @(Get-BundleManifest $Bundle)
$setup = (Get-Item -LiteralPath $Installer).FullName
if (!$setup.EndsWith("-windows-$arch-setup.exe")) {
    throw "Unexpected installer for $arch"
}
Invoke-Setup $setup
try {
    if (!(Test-Path -LiteralPath $registration) -or !(Test-Path -LiteralPath $uninstaller -PathType Leaf)) {
        throw 'Setup did not register the expected machine-wide uninstaller.'
    }
    $acl = Get-Acl -LiteralPath $plugin
    if (!$acl.AreAccessRulesProtected) {
        throw 'The plugin directory inherits permissions from ProgramData.'
    }
    $write = [Security.AccessControl.FileSystemRights]'Write,Delete,DeleteSubdirectoriesAndFiles,ChangePermissions,TakeOwnership'
    foreach ($rule in $acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier])) {
        if ($rule.AccessControlType -eq 'Allow' -and ($rule.FileSystemRights -band $write) -and
            $rule.IdentityReference.Value -notin 'S-1-5-18', 'S-1-5-32-544') {
            throw "Unexpected write permissions for $($rule.IdentityReference)"
        }
    }
    $difference = Compare-Object $expected @(Get-BundleManifest $plugin) -CaseSensitive
    if ($difference) {
        throw "Installed files differ from staging: $difference"
    }
    # Repeat the installation to exercise upgrade detection and uninstall log reuse.
    Invoke-Setup $setup
    # Redirect a nested directory to our own backup and check both elevated operations.
    $nested = Join-Path $plugin 'data\docs\ko'
    $backup = Join-Path $plugin ([guid]::NewGuid().ToString())
    [IO.Directory]::Move($nested, $backup)
    try {
        $null = New-Item -ItemType Junction -Path $nested -Target $backup
        Invoke-Setup $setup -ExpectedExit 7
        Invoke-Setup $uninstaller -ExpectedExit 1
    } finally {
        if ((Get-Item -LiteralPath $nested -Force -ErrorAction SilentlyContinue).LinkType -eq 'Junction') {
            [IO.Directory]::Delete($nested, $false)
        }
        [IO.Directory]::Move($backup, $nested)
    }
    if (Compare-Object $expected @(Get-BundleManifest $plugin) -CaseSensitive) {
        throw 'Blocked setup or uninstall changed the payload.'
    }
} finally {
    Invoke-Setup $uninstaller
}
# The temporary second-stage uninstaller can outlive the original process.
for ($attempt = 0; $attempt -lt 100 -and (Test-Path -LiteralPath $uninstallRoot); $attempt++) {
    Start-Sleep -Milliseconds 100
}
foreach ($path in $plugin, $uninstallRoot, $registration) {
    if (Test-Path -LiteralPath $path) {
        throw "Uninstall left $path behind"
    }
}

# Exit 7 means PrepareToInstall rejected a directory managed outside Setup.
$sentinel = [guid]::NewGuid().ToString()
$null = New-Item -ItemType Directory -Path $plugin
$marker = Join-Path $plugin "$sentinel.txt"
$null = New-Item -ItemType File -Path $marker -Value $sentinel
Invoke-Setup $setup -ExpectedExit 7
if ((Get-Content -Raw -LiteralPath $marker) -cne $sentinel -or
    @(Get-ChildItem -Force -LiteralPath $plugin).Count -ne 1 -or
    (Test-Path -LiteralPath $registration) -or (Test-Path -LiteralPath $uninstallRoot)) {
    throw 'Setup modified an unmanaged installation.'
}
Remove-Item -LiteralPath $marker
[IO.Directory]::Delete($plugin, $false)
Write-Output "Verified $($expected.Count) payload hashes, permissions, reinstall, junction refusal, removal and conflict handling."
