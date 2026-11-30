#Requires -Version 5.1
[CmdletBinding()]
param(
    [string]$Version = '2.2.0',
    [string]$Target = 'x86_64-pc-windows-msvc',
    [string]$BinaryPath = '',
    [string]$OutDir = '',
    [switch]$SkipBuild,
    [switch]$PortableOnly,
    [switch]$Help
)

$ErrorActionPreference = 'Stop'

if ($Help) {
    Write-Output @'
Usage: build-installer.ps1 [OPTIONS]

Build a Windows portable ZIP archive and (optionally) an Inno Setup 6 installer
for CleverGit (no Windows Explorer shell extensions included).

Parameters:
  -Version <ver>       Package version (default: 2.2.0)
  -Target <triple>     Rust target triple (default: x86_64-pc-windows-msvc)
  -BinaryPath <path>   Use prebuilt clevergit.exe instead of building
  -OutDir <dir>        Output directory (default: target\packaging\windows)
  -SkipBuild           Use existing target\<Target>\release\clevergit.exe
  -PortableOnly        Build portable ZIP only; skip ISCC.exe installer build
  -Help                Show this help message
'@
    exit 0
}

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $RepoRoot 'target\packaging\windows'
} elseif (-not [System.IO.Path]::IsPathRooted($OutDir)) {
    $OutDir = Join-Path (Get-Location).Path $OutDir
}

if ([string]::IsNullOrWhiteSpace($BinaryPath)) {
    if (-not $SkipBuild) {
        if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
            throw 'cargo was not found in PATH.'
        }
        Push-Location $RepoRoot
        try {
            & cargo build --release --target $Target --bin clevergit
            if ($LASTEXITCODE -ne 0) {
                throw "cargo build failed with exit code $LASTEXITCODE"
            }
        } finally {
            Pop-Location
        }
    }
    $BinaryPath = Join-Path $RepoRoot "target\$Target\release\clevergit.exe"
} elseif (-not [System.IO.Path]::IsPathRooted($BinaryPath)) {
    $BinaryPath = Join-Path (Get-Location).Path $BinaryPath
}

if (-not (Test-Path -LiteralPath $BinaryPath -PathType Leaf)) {
    throw "CleverGit binary not found at '$BinaryPath'."
}

New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$StageDir = Join-Path $OutDir 'stage'
if (Test-Path -LiteralPath $StageDir) {
    Remove-Item -LiteralPath $StageDir -Recurse -Force
}
New-Item -ItemType Directory -Path $StageDir -Force | Out-Null

Copy-Item -LiteralPath $BinaryPath -Destination (Join-Path $StageDir 'clevergit.exe') -Force
Copy-Item -LiteralPath (Join-Path $RepoRoot 'LICENSE') -Destination (Join-Path $StageDir 'LICENSE') -Force
Copy-Item -LiteralPath (Join-Path $RepoRoot 'packaging\README.md') -Destination (Join-Path $StageDir 'README.md') -Force

# Generate clevergit.ico from assets\clevergit-logo.png (512x512 RGBA PNG)
$SrcPng = Join-Path $RepoRoot 'assets\clevergit-logo.png'
$DstIco = Join-Path $StageDir 'clevergit.ico'
$MagickCmd = Get-Command magick -ErrorAction SilentlyContinue
if ($MagickCmd) {
    & $MagickCmd.Source $SrcPng -define icon:auto-resize=256,128,64,48,32,16 $DstIco
    if ($LASTEXITCODE -ne 0) {
        throw "ImageMagick icon generation failed with exit code $LASTEXITCODE"
    }
} else {
    # Write a valid Vista+ PNG-wrapped ICO container without external dependencies
    $pngBytes = [System.IO.File]::ReadAllBytes($SrcPng)
    $ms = New-Object System.IO.MemoryStream
    $bw = New-Object System.IO.BinaryWriter($ms)
    try {
        # ICONDIR: Reserved(2)=0, Type(2)=1 (ICO), Count(2)=1
        $bw.Write([uint16]0)
        $bw.Write([uint16]1)
        $bw.Write([uint16]1)
        # ICONDIRENTRY: Width(1)=0 (256+), Height(1)=0, ColorCount(1)=0, Reserved(1)=0
        $bw.Write([byte]0)
        $bw.Write([byte]0)
        $bw.Write([byte]0)
        $bw.Write([byte]0)
        # Planes(2)=1, BitCount(2)=32, BytesInRes(4), ImageOffset(4)=22
        $bw.Write([uint16]1)
        $bw.Write([uint16]32)
        $bw.Write([uint32]$pngBytes.Length)
        $bw.Write([uint32]22)
        $bw.Write($pngBytes)
        [System.IO.File]::WriteAllBytes($DstIco, $ms.ToArray())
    } finally {
        $bw.Dispose()
        $ms.Dispose()
    }
}

$PortableZip = Join-Path $OutDir "CleverGit-$Version-windows-x64-portable.zip"
if (Test-Path -LiteralPath $PortableZip) {
    Remove-Item -LiteralPath $PortableZip -Force
}
Compress-Archive -Path (Join-Path $StageDir '*') -DestinationPath $PortableZip -Force
Write-Output "Built portable Windows archive: $PortableZip"

if (-not $PortableOnly) {
    $IsccCmd = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    $IsccPath = if ($IsccCmd) {
        $IsccCmd.Source
    } else {
        $Candidate = Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'
        if (Test-Path -LiteralPath $Candidate -PathType Leaf) { $Candidate } else { $null }
    }

    if (-not $IsccPath) {
        throw 'ISCC.exe (Inno Setup 6) not found. Install Inno Setup 6 or pass -PortableOnly.'
    }

    $IssFile = Join-Path $PSScriptRoot 'clevergit.iss'
    & $IsccPath "/DMyAppVersion=$Version" "/DStageDir=$StageDir" "/O$OutDir" $IssFile
    if ($LASTEXITCODE -ne 0) {
        throw "ISCC.exe failed with exit code $LASTEXITCODE"
    }
    Write-Output "Built Windows installer in: $OutDir"
}
