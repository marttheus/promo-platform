# Lança uma versão: troca o número no Cargo.toml (e no package.json), faz o commit, cria a tag
# vX.Y.Z com as notas e envia ao GitHub. O workflow "Release" gera e publica o instalador, e
# os apps instalados veem a versão nova em até 6 h (ou na hora, em Ajustes → Procurar atualização).
# Uso:  .\scripts\lancar-versao.ps1 0.2.0 "Pop-up com botão de copiar cupom"
#       .\scripts\lancar-versao.ps1 0.2.0 "..." -DryRun   (só mostra o que faria)
param(
    [Parameter(Mandatory)][string]$Versao,
    [Parameter(Mandatory)][string]$Notas,
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'

if ($Versao -notmatch '^\d+\.\d+\.\d+$') { throw "Versão deve ser X.Y.Z (recebi '$Versao')" }
$raiz = Split-Path -Parent $PSScriptRoot
Set-Location $raiz

if (git status --porcelain) { throw 'Há alterações não commitadas. Faça o commit antes de lançar.' }
if ((git branch --show-current) -ne 'main') { throw 'Lance a partir da main.' }
if (git tag -l "v$Versao") { throw "A tag v$Versao já existe." }

$cargo = Join-Path $raiz 'Cargo.toml'
$texto = [IO.File]::ReadAllText($cargo)
if ($texto -notmatch '(?ms)\[workspace\.package\].*?^version = "([^"]+)"') { throw 'Versão não encontrada no Cargo.toml' }
$atual = $Matches[1]
if ([version]$Versao -le [version]$atual) { throw "A versão nova ($Versao) precisa ser maior que a atual ($atual)." }

Write-Host "Versão: $atual -> $Versao"
if ($DryRun) { Write-Host "Notas: $Notas"; return }

$utf8 = New-Object Text.UTF8Encoding $false
function Set-Versao([string]$arquivo, [string]$de, [string]$para) {
    $t = [IO.File]::ReadAllText($arquivo)
    $novo = [regex]::Replace($t, $de, $para)
    [IO.File]::WriteAllText($arquivo, $novo, $utf8)
}

Set-Versao $cargo "(?m)^version = `"$([regex]::Escape($atual))`"" "version = `"$Versao`""
# Dependências internas (path) também levam o número da versão.
Get-ChildItem -Recurse -Filter Cargo.toml -Path (Join-Path $raiz 'crates'), (Join-Path $raiz 'app\src-tauri') | ForEach-Object {
    Set-Versao $_.FullName "version = `"$([regex]::Escape($atual))`", path" "version = `"$Versao`", path"
}
Push-Location (Join-Path $raiz 'app')
npm version $Versao --no-git-tag-version --allow-same-version | Out-Null
Pop-Location
if ($LASTEXITCODE) { throw 'npm version falhou' }

cargo update --workspace
if ($LASTEXITCODE) { throw 'cargo update falhou' }

git add -A
git commit -m "Versão $Versao"
git tag -a "v$Versao" -m $Notas
git push origin main "v$Versao"
if ($LASTEXITCODE) { throw "O push falhou. Commit e tag ficaram locais; rode: git push origin main v$Versao" }
Write-Host "Enviado. Acompanhe em: gh run watch  (ou na aba Actions do repositório)"
