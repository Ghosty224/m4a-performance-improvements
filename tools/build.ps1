param([switch]$Install)

$root = Split-Path $PSScriptRoot
$mods = "$env:LOCALAPPDATA\CNF-Larp-Community\mods"
$out = "$root\target\publish"
$package = "$out\viceradio"
$saved = $env:CARGO_ENCODED_RUSTFLAGS

$flags = @(
    "--remap-path-prefix=$env:USERPROFILE=home",
    "--remap-path-prefix=$root=viceradio",
    "-Clink-arg=/PDBALTPATH:%_PDB%"
)
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
cargo build --release --locked --manifest-path "$root\Cargo.toml" --target-dir $out
$built = $LASTEXITCODE -eq 0
$env:CARGO_ENCODED_RUSTFLAGS = $saved
if (-not $built) {
    Write-Host "Build failed."
    exit 1
}

$dll = "$out\release\viceradio.dll"
$bytes = [IO.File]::ReadAllBytes($dll)
$name = Split-Path $env:USERPROFILE -Leaf
$private = "\Users\$name", "/Users/$name", "/home/$name"
$texts = [Text.Encoding]::ASCII.GetString($bytes), [Text.Encoding]::Unicode.GetString($bytes)
if ($texts | Where-Object { $text = $_; $private | Where-Object { $text.IndexOf($_, [StringComparison]::OrdinalIgnoreCase) -ge 0 } }) {
    Write-Host "The plugin contains a path with your Windows user name: not packaged."
    exit 1
}

$version = (Select-String -Path "$root\Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$zip = "$out\viceradio-$version.zip"
New-Item -ItemType Directory -Force $package | Out-Null
Copy-Item $dll "$package\viceradio.asi" -Force
Copy-Item "$root\assets\viceradio.ttpf" $package -Force
Compress-Archive -Path "$package\*" -DestinationPath $zip -Force
Write-Host "Packaged $zip"

if (-not $Install) {
    exit 0
}
if (-not (Test-Path $mods)) {
    Write-Host "No mods folder at ${mods}: not installed."
    exit 1
}
Remove-Item "$mods\viceradio.asi.*.old" -ErrorAction SilentlyContinue
if (Test-Path "$mods\viceradio.asi") {
    Rename-Item "$mods\viceradio.asi" "viceradio.asi.$(Get-Date -Format yyyyMMddHHmmss).old"
}
Copy-Item "$package\*" $mods -Force
Write-Host "Installed in $mods. Reload the plugins in the game to use it."
