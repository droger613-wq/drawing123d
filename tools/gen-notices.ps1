<#
.SYNOPSIS
    產生 packaging/THIRD_PARTY_NOTICES.md 的「Rust 套件」一節（P3-07）。
.DESCRIPTION
    依 cargo metadata 找出 drawing123d 與 drawing123d-cli 實際依賴到的外部套件（不含 dev 依賴、
    不含工作區內的路徑套件），依名稱排序寫入文件中以標記包住的區段。重跑只更新該區段，
    區段以外的手寫內容不動。授權欄位空白的套件列在表格中並標「需人工確認」，最後另列清單。
.EXAMPLE
    pwsh -File tools/gen-notices.ps1
#>
[CmdletBinding()]
param(
    [string]$Out
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if (-not $Out) { $Out = Join-Path $root 'packaging\THIRD_PARTY_NOTICES.md' }

$begin = '<!-- BEGIN RUST PACKAGES（由 tools/gen-notices.ps1 產生，請勿手改此區段） -->'
$end = '<!-- END RUST PACKAGES -->'

Push-Location $root
try {
    $json = & cargo metadata --format-version 1 --locked --offline
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata 失敗' }
}
finally { Pop-Location }
$meta = ($json -join "`n") | ConvertFrom-Json

$pkgById = @{}
foreach ($p in $meta.packages) { $pkgById[$p.id] = $p }
$nodeById = @{}
foreach ($n in $meta.resolve.nodes) { $nodeById[$n.id] = $n }

# 從兩個應用程式出發，走正式依賴與建置依賴（不走 dev 依賴）
$queue = New-Object System.Collections.Generic.Queue[string]
foreach ($p in $meta.packages) {
    if ($p.name -in @('drawing123d', 'drawing123d-cli')) { $queue.Enqueue($p.id) }
}
if ($queue.Count -eq 0) { throw '找不到 drawing123d 套件' }

$seen = @{}
while ($queue.Count -gt 0) {
    $id = $queue.Dequeue()
    if ($seen.ContainsKey($id)) { continue }
    $seen[$id] = $true
    $node = $nodeById[$id]
    if ($null -eq $node) { continue }
    foreach ($d in $node.deps) {
        $needed = @($d.dep_kinds | Where-Object { $null -eq $_.kind -or $_.kind -eq 'build' })
        if ($needed.Count -gt 0) { $queue.Enqueue($d.pkg) }
    }
}

# 外部套件 = 有 source（registry 或 git）；工作區內的路徑套件（source 為空）不列
$external = @($seen.Keys | ForEach-Object { $pkgById[$_] } | Where-Object { $null -ne $_ -and $null -ne $_.source })
$rows = @($external | Sort-Object name, version)

$lines = New-Object System.Collections.Generic.List[string]
$lines.Add("共 $($rows.Count) 個外部 Rust 套件（依名稱排序）。")
$lines.Add('')
$lines.Add('| 套件 | 版本 | 授權 |')
$lines.Add('|---|---|---|')
$unknown = New-Object System.Collections.Generic.List[string]
foreach ($r in $rows) {
    $lic = [string]$r.license
    if ([string]::IsNullOrWhiteSpace($lic)) {
        $lic = '需人工確認'
        $unknown.Add("$($r.name) $($r.version)")
    }
    $lic = $lic.Replace('|', '\|')
    $lines.Add("| $($r.name) | $($r.version) | $lic |")
}
if ($unknown.Count -gt 0) {
    $lines.Add('')
    $lines.Add('**需人工確認（授權欄位空白）：**')
    foreach ($u in $unknown) { $lines.Add("- $u") }
}
$section = ($begin + "`n" + ($lines -join "`n") + "`n" + $end)

$text = if (Test-Path $Out) { [IO.File]::ReadAllText($Out, [Text.UTF8Encoding]::new($false)) } else { throw "找不到 $Out；請先建立文件並放入標記。" }
$text = $text.Replace("`r`n", "`n")
$b = $text.IndexOf($begin)
$e = $text.IndexOf($end)
if ($b -lt 0 -or $e -lt 0 -or $e -lt $b) { throw "文件缺少區段標記：$begin / $end" }
$new = $text.Substring(0, $b) + $section + $text.Substring($e + $end.Length)
[IO.File]::WriteAllText($Out, $new.Replace("`n", "`r`n"), [Text.UTF8Encoding]::new($false))

Write-Host "已更新 $Out：$($rows.Count) 個套件，需人工確認 $($unknown.Count) 個。"
if ($unknown.Count -gt 0) { $unknown | ForEach-Object { Write-Host "  需人工確認：$_" } }
exit 0
