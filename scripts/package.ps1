# Run with PowerShell 7 from the checkout root.
$ErrorActionPreference = 'Stop'
if (!(Test-Path apps/aether-cli/Cargo.toml) -or ![Environment]::Is64BitProcess -or !(rustc -vV | Select-String 'host: x86_64-pc-windows-msvc')) { throw 'Use x64 Windows MSVC in the repository root' }
# Remove developer paths from Rust panic locations, including Cargo sources.
$prior = $env:CARGO_ENCODED_RUSTFLAGS
try {
 $roots = @($HOME, $env:CARGO_HOME, $env:RUSTUP_HOME, (Get-Location).Path) | Where-Object { $_ }
 $flags = foreach ($root in $roots) { "--remap-path-prefix=$root=/build" }
 $env:CARGO_ENCODED_RUSTFLAGS = (@($prior) + $flags | Where-Object { $_ }) -join [char]31
 cargo build -p aether-cli --release --locked --offline
 if ($LASTEXITCODE) { throw 'Build failed' }
} finally { $env:CARGO_ENCODED_RUSTFLAGS = $prior }
$name = 'aether-v0.1.0-windows-x86_64'
$build = New-Item -ItemType Directory -Path "target/packages/$([guid]::NewGuid())" -Force
$dir = New-Item -ItemType Directory -Path "$build/$name"
$meta = cargo metadata --format-version 1 --locked --offline --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
if ($LASTEXITCODE) { throw 'Missing local Cargo sources' }
Copy-Item "$($meta.target_directory)/release/aether.exe",README.md,LICENSE,CHANGELOG.md $dir
$bytes = [IO.File]::ReadAllBytes("$dir/aether.exe")
foreach ($encoding in @([Text.Encoding]::UTF8, [Text.Encoding]::Unicode)) {
 $body = $encoding.GetString($bytes)
 if ($body.Contains($HOME, [StringComparison]::OrdinalIgnoreCase)) { throw 'Private home path in executable' }
}
$files = git ls-files --cached -- docs
foreach ($item in $files) {
 if ($item -notmatch '^docs/[a-z0-9-]+\.md$|^docs/charts/(selective-inference|output-budget|streaming|threads)\.png$|^docs/images/(overview|benchmarks)\.png$') {continue}
 $dst = Join-Path $dir $item
 New-Item -ItemType Directory -Force (Split-Path $dst) | Out-Null
 Copy-Item -LiteralPath $item -Destination $dst
}
$fixtures = git ls-files -- 'fixtures/context/v1/*.json' 'fixtures/retrieval/v1/*.json' 'fixtures/routing/*.json' 'fixtures/verification/*.json' 'fixtures/workloads/*.json'
foreach ($item in (@('configs/default.toml','benchmarks/README.md','apps/aether-cli/src/web/openapi.json') + $fixtures)) {
 $dst=Join-Path $dir $item
 New-Item -ItemType Directory -Force (Split-Path $dst)|Out-Null
 Copy-Item $item $dst
}
New-Item -ItemType Directory "$dir/examples","$dir/licenses"|Out-Null
Copy-Item configs/default.toml,fixtures/verification/example.json "$dir/examples"
$tree = cargo tree -p aether-cli --locked --offline --edges normal,build --prefix none --format '{p}'
if ($LASTEXITCODE) { throw 'Dependency resolution failed' }
$keys = $tree | ForEach-Object { ($_ -split ' ')[0..1] -join ' ' }
$notices = foreach ($p in ($meta.packages | Sort-Object name,version)) {
 if (!$p.source -or $keys -notcontains "$($p.name) v$($p.version)") { continue }
 $id = "$($p.name)-$($p.version)"
 $source = Split-Path $p.manifest_path
 foreach ($license in (Get-ChildItem $source -File | Where-Object Name -Match '^(LICENSE|COPYING|NOTICE|UNLICENSE|LICENCE)')) {
   Copy-Item $license.FullName "$dir/licenses/$id-$($license.Name).txt"
 }
 "$id  $($p.license)  https://crates.io/crates/$($p.name)/$($p.version)"
}
$notices | Set-Content "$dir/THIRD-PARTY.txt" -Encoding utf8
function Write-AetherDigest($file) { "$((Get-FileHash $file -Algorithm SHA256).Hash.ToLower())  $(Split-Path $file -Leaf)" }
Write-AetherDigest "$dir/aether.exe" | Set-Content "$dir/SHA256SUMS" -Encoding ascii
$zip = [IO.Compression.ZipFile]::Open("$dir.zip",'Create')
try {
 foreach ($file in (Get-ChildItem $dir -File -Recurse | Sort-Object FullName)) {
  $relative=[IO.Path]::GetRelativePath($build.FullName,$file.FullName).Replace('\','/')
  $entry=$zip.CreateEntry($relative)
  $entry.LastWriteTime=[DateTimeOffset]::new(2000,1,1,0,0,0,[TimeSpan]::Zero)
  $stream=$entry.Open()
  try {
    $inputFile = $file.OpenRead()
    try { $inputFile.CopyTo($stream) } finally { $inputFile.Dispose() }
  } finally { $stream.Dispose() }
 }
} finally { $zip.Dispose() }
Write-AetherDigest "$dir.zip"|Set-Content "$dir.zip.sha256" -Encoding ascii
Write-Output "$dir.zip"
