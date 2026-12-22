# Installs or updates Kastro on Windows from the latest GitHub release:
#
#   irm https://raw.githubusercontent.com/iberi22/midulive-AgentFirst-kastro/main/scripts/install.ps1 | iex
#
# The app goes to %LOCALAPPDATA%\Programs\Kastro, with a Start menu shortcut and
# an entry in Settings > Apps to uninstall it. No administrator rights needed.
# KASTRO_REPO (or MIDULIVE_REPO) installs from another repository's releases.

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

function Get-Sha256($path) {
    $stream = [IO.File]::OpenRead($path)
    try { -join ([Security.Cryptography.SHA256]::Create().ComputeHash($stream) | ForEach-Object { $_.ToString('x2') }) }
    finally { $stream.Dispose() }
}

# Once releases are signed, set this to the certificate's subject, as
# (Get-AuthenticodeSignature midulive.exe).SignerCertificate.Subject prints it:
# the installer then refuses a midulive.exe that the certificate didn't sign.
$publisher = ''

function Install-Kastro {
    $repo = if ($env:KASTRO_REPO) { $env:KASTRO_REPO } elseif ($env:MIDULIVE_REPO) { $env:MIDULIVE_REPO } else { 'iberi22/midulive-AgentFirst-kastro' }
    if (-not [Environment]::Is64BitOperatingSystem) { throw 'Kastro needs 64-bit Windows.' }
    if ([Environment]::OSVersion.Version.Build -lt 19041) { throw 'Kastro needs Windows 10 2004 or later.' }

    $release = Invoke-RestMethod "https://api.github.com/repos/$repo/releases/latest" -Headers @{ 'User-Agent' = 'kastro-installer' }
    $zipAsset = $release.assets | Where-Object { $_.name -like 'Kastro-*-windows-x64.zip' } | Select-Object -First 1
    if (-not $zipAsset) { throw "The latest release of $repo ($($release.tag_name)) has no Windows build." }
    $sumAsset = $release.assets | Where-Object { $_.name -eq "$($zipAsset.name).sha256" } | Select-Object -First 1
    if (-not $sumAsset) { throw "The release has no checksum for $($zipAsset.name)." }

    $dir = Join-Path $env:LOCALAPPDATA 'Programs\Kastro'
    $exe = Join-Path $dir 'kastro.exe'
    if (Get-Process kastro -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) {
        throw 'Close Kastro and run the installer again.'
    }

    $temp = Join-Path ([IO.Path]::GetTempPath()) ("kastro-" + [Guid]::NewGuid())
    $keep = $false
    New-Item -ItemType Directory $temp | Out-Null
    try {
        Write-Host "Downloading Kastro $($release.tag_name)..."
        $zip = Join-Path $temp $zipAsset.name
        Invoke-WebRequest $zipAsset.browser_download_url -OutFile $zip -UseBasicParsing
        $expected = ((Invoke-RestMethod $sumAsset.browser_download_url) -split '\s+')[0].Trim().ToLowerInvariant()
        $actual = Get-Sha256 $zip
        if ($expected -ne $actual) { throw "The download is damaged (SHA-256 $actual, expected $expected)." }

        $unpacked = Join-Path $temp 'app'
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::ExtractToDirectory($zip, $unpacked)
        $unpackedExe = Join-Path $unpacked 'kastro.exe'
        if (-not (Test-Path $unpackedExe)) { throw 'The package has no kastro.exe.' }
        if ($publisher) {
            # midulive.exe and every other .exe or .dll in the package: a DLL next to
            # it would load into the app too. The package only ships midulive.exe, so
            # any other program file has to come from the same publisher. midulive.exe
            # is named on its own so the check never passes with nothing to check.
            $programs = @(Get-Item $unpackedExe) + @(Get-ChildItem $unpacked -Recurse -File -Include *.exe, *.dll)
            foreach ($program in $programs) {
                $signature = Get-AuthenticodeSignature $program.FullName
                if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -ne $publisher) {
                    throw "$($program.Name) is not signed by $publisher ($($signature.Status))."
                }
            }
        }
        # The previous version moves aside and comes back if the new one can't take its place.
        $previous = Join-Path $temp 'previous'
        if (Test-Path $dir) { Move-Item $dir $previous -ErrorAction Stop }
        New-Item -ItemType Directory (Split-Path $dir) -Force | Out-Null
        try { Move-Item $unpacked $dir -ErrorAction Stop }
        catch {
            $failure = $_
            if (Test-Path $previous) {
                # If it can't come back either, the temporary folder keeps it.
                try { Move-Item $previous $dir -ErrorAction Stop }
                catch {
                    $keep = $true
                    throw "Kastro could not be updated ($($failure.Exception.Message)); the previous version is in $previous."
                }
            }
            throw $failure
        }
    } finally {
        if (-not $keep) { Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue }
    }

    $shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Kastro.lnk'
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
    $link.TargetPath = $exe
    $link.WorkingDirectory = $dir
    $link.Save()

    # Uninstall: Settings > Apps runs this script, which removes everything above
    # (the settings and the log in %APPDATA% and %LOCALAPPDATA% stay).
    $uninstall = Join-Path $dir 'uninstall.ps1'
    $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Kastro'
    $quoted = { param($path) $path.Replace("'", "''") }
    @"
`$ErrorActionPreference = 'Stop'
if (Get-Process kastro -ErrorAction SilentlyContinue | Where-Object { `$_.Path -eq '$(& $quoted $exe)' }) {
    throw 'Close Kastro before uninstalling it.'
}
Remove-Item '$(& $quoted $shortcut)' -Force -ErrorAction SilentlyContinue
Set-Location `$env:TEMP
Remove-Item '$(& $quoted $dir)' -Recurse -Force
Remove-Item '$key' -Recurse -Force -ErrorAction SilentlyContinue
"@ | Set-Content $uninstall -Encoding UTF8

    New-Item $key -Force | Out-Null
    $values = @{
        DisplayName     = 'Kastro'
        DisplayVersion  = $release.tag_name.TrimStart('v')
        Publisher       = 'iberi22'
        DisplayIcon     = $exe
        InstallLocation = $dir
        UninstallString = "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$uninstall`""
    }
    foreach ($name in $values.Keys) { Set-ItemProperty $key -Name $name -Value $values[$name] }
    Set-ItemProperty $key -Name NoModify -Value 1 -Type DWord
    Set-ItemProperty $key -Name NoRepair -Value 1 -Type DWord

    Write-Host "Kastro $($release.tag_name) is installed. Open it from the Start menu."
}

Install-Kastro
