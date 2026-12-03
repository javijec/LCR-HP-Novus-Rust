param([Parameter(Mandatory=$true)][string]$ProjectFolder,
      [string]$OutputFolder = ".\extraccion-labview")
$ErrorActionPreference = "Stop"
$root = (Resolve-Path -LiteralPath $ProjectFolder).Path
$out = [System.IO.Path]::GetFullPath($OutputFolder)
New-Item -ItemType Directory -Force -Path $out | Out-Null
if (!(Get-Command lvkit -ErrorAction SilentlyContinue)) { throw "Instalar LVKit primero: py -m pip install lvkit" }
$fail = @()
Get-ChildItem -LiteralPath $root -Recurse -File -Filter '*.vi' | ForEach-Object {
    $rel = $_.FullName.Substring($root.Length).TrimStart([char]92,[char]47)
    $name = $rel -replace '[\\/]', '__'
    $target = Join-Path $out ($name + '.txt')
    & lvkit describe $_.FullName --verbose 2>&1 | Out-File -LiteralPath $target -Encoding utf8
    if ($LASTEXITCODE -ne 0) { $fail += "$rel : $LASTEXITCODE" }
}
$fail | Out-File -LiteralPath (Join-Path $out 'errores.txt') -Encoding utf8
Write-Host "Resultados: $out. Fallos: $($fail.Count). Revisar errores.txt antes de compartir."
