$ErrorActionPreference = "Stop"

$Repo = "perdub/starry"
$Asset = "starry-windows-x86_64.exe"
$BaseUrl = "https://github.com/$Repo/releases/latest/download"
$Url = "$BaseUrl/$Asset"
$ShaUrl = "$Url.sha256"

$InstallDir = Join-Path $env:LOCALAPPDATA "Programs\starry"
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("starry-install-" + [System.Guid]::NewGuid())
New-Item -ItemType Directory -Force -Path $TempDir | Out-Null

try {
    $TempExe = Join-Path $TempDir $Asset
    Write-Host "Скачиваю $Url..."
    Invoke-WebRequest -Uri $Url -OutFile $TempExe

    try {
        $TempSha = Join-Path $TempDir "$Asset.sha256"
        Invoke-WebRequest -Uri $ShaUrl -OutFile $TempSha
        $Expected = ((Get-Content $TempSha -Raw).Trim() -split '\s+')[0].ToLower()
        $Actual = (Get-FileHash -Path $TempExe -Algorithm SHA256).Hash.ToLower()
        if ($Expected -ne $Actual) {
            throw "Не совпала контрольная сумма SHA256"
        }
    } catch {
        if ($_.Exception.Message -like "*SHA256*") { throw }
    }

    $Dest = Join-Path $InstallDir "starry.exe"
    Move-Item -Force -Path $TempExe -Destination $Dest

    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (-not ($UserPath -split ';' | Where-Object { $_ -eq $InstallDir })) {
        $NewPath = if ([string]::IsNullOrEmpty($UserPath)) { $InstallDir } else { "$UserPath;$InstallDir" }
        [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
        $env:Path = "$env:Path;$InstallDir"
    }

    Write-Host "Установлено: $Dest"
    & $Dest --version
} finally {
    Remove-Item -Recurse -Force -Path $TempDir -ErrorAction SilentlyContinue
}
