<#
.SYNOPSIS
    三平台共用的驗證流程（AGENTS.md §5）：測試、無 warning 的建置、Release 建置。
.DESCRIPTION
    任一步失敗就以非 0 結束。預設加 --offline（使用已快取的依賴）；要連網更新依賴時加 -Online。
    需要先設定環境變數 OCCT_ROOT（見 docs/p3-cards/P3-06.md 步驟 0）。
.EXAMPLE
    pwsh -File tools/verify.ps1
#>
[CmdletBinding()]
param(
    [switch]$Online
)

$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

$offline = if ($Online) { @() } else { @('--offline') }

# 執行一步 cargo：輸出全部顯示；失敗或（需要時）出現 warning 就丟出例外
function Invoke-Step {
    param(
        [string]$Title,
        [string[]]$CargoArgs,
        [switch]$RejectWarnings
    )

    Write-Host "== $Title" -ForegroundColor Cyan
    $lines = @(& cargo @CargoArgs 2>&1 | ForEach-Object { "$_" })
    $lines | ForEach-Object { Write-Host $_ }
    $code = $LASTEXITCODE

    if ($code -ne 0) { throw "失敗：$Title（cargo 結束碼 $code）" }
    if ($RejectWarnings) {
        $warn = @($lines | Where-Object { $_ -match '\bwarning\b' })
        if ($warn.Count -gt 0) { throw "失敗：$Title 出現 warning（$($warn.Count) 行）" }
    }
    Write-Host "通過：$Title" -ForegroundColor Green
}

try {
    Invoke-Step -Title '測試' -CargoArgs (@('test', '--workspace', '--locked') + $offline)
    Invoke-Step -Title '建置（不可有 warning）' -CargoArgs (@('build', '--locked') + $offline) -RejectWarnings
    Invoke-Step -Title 'Release 建置' -CargoArgs (@('build', '--release', '--locked') + $offline + @('-p', 'ui-kit-gallery', '-p', 'drawing123d'))
}
catch {
    Write-Host $_.Exception.Message -ForegroundColor Red
    exit 1
}

Write-Host '驗證全部通過。' -ForegroundColor Green
exit 0
