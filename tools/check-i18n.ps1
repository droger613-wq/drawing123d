# 多語系檢查（T1.10）。用法（在專案根目錄）：
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools/check-i18n.ps1
#   加 -Strict：已登記的「待遷移」字串也算失敗（看真實殘留數）。
#   加 -ShowAll：列出所有登記項目、所有待遷移位置與可能未使用的 key。
#
# 檢查三件事，任一失敗即以結束碼 1 退出：
#   1. 翻譯檔：zh-TW.toml 與 en.toml 的 key 集合一致、同一 key 的 {佔位符} 名稱一致、值不可為空。
#   2. 缺 key：apps/** 中 t／tr／t_args／tr_args 第一個參數、或長得像 key（前綴為已知分類）的字串，
#      必須在兩份翻譯檔都存在。
#   3. 殘留中文：apps/** 的中文字面值（排除註解、#[cfg(test)] 區塊、*_tests.rs、tests/ 下的檔案）
#      必須登記在 tools/check-i18n.allow.txt，否則失敗。
#
# 為什麼用 PowerShell 而不是 Rust 測試：掃描只看原始文字，不需要編譯，OCCT 沒備妥時也能跑；
# 登記清單是純文字，不熟 Rust 的人也能改。key 集合與佔位符的守門仍保留在 crates/i18n/tests/keys.rs，
# 兩邊檢查的是同一件事，本腳本不取代它。

param(
    [switch]$Strict,
    [switch]$ShowAll
)

$ErrorActionPreference = 'Stop'
try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch { }

$utf8 = [System.Text.UTF8Encoding]::new($false)
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$localesDir = Join-Path $root 'assets/locales'
$appsDir = Join-Path $root 'apps'
$allowPath = Join-Path $PSScriptRoot 'check-i18n.allow.txt'

$script:errors = [System.Collections.Generic.List[string]]::new()
$script:warnings = [System.Collections.Generic.List[string]]::new()

function Add-Problem([string]$msg) { $script:errors.Add($msg) }

function Get-RelPath([string]$full) {
    return $full.Substring($root.Length).TrimStart('\', '/').Replace('\', '/')
}

# 只支援本專案翻譯檔的寫法：[表]、key = "單行字串"、# 註解。遇到其他寫法直接報錯，避免悄悄漏讀。
function Read-Catalog([string]$path) {
    $map = [ordered]@{}
    $table = ''
    $lineNo = 0
    foreach ($line in [System.IO.File]::ReadAllLines($path, $utf8)) {
        $lineNo++
        $t = $line.Trim()
        if ($t -eq '' -or $t.StartsWith('#')) { continue }
        if ($t -match '^\[([A-Za-z0-9_.\-]+)\]$') { $table = $Matches[1]; continue }
        if ($t -match '^([A-Za-z0-9_\-]+)\s*=\s*"((?:\\.|[^"\\])*)"$') {
            $key = if ($table) { "$table.$($Matches[1])" } else { $Matches[1] }
            if ($map.Contains($key)) { Add-Problem "$(Get-RelPath $path):$lineNo 重複的 key：$key" }
            else { $map[$key] = $Matches[2] }
            continue
        }
        Add-Problem "$(Get-RelPath $path):$lineNo 無法解析的行（只支援單行字串）：$t"
    }
    return , $map
}

function Get-PlaceholderText([string]$text) {
    $names = [System.Collections.Generic.SortedSet[string]]::new([StringComparer]::Ordinal)
    foreach ($m in [regex]::Matches($text, '\{([A-Za-z0-9_]+)\}')) { [void]$names.Add($m.Groups[1].Value) }
    return ($names -join ',')
}

# ---- 1. 翻譯檔一致性 ----
$zhPath = Join-Path $localesDir 'zh-TW.toml'
$enPath = Join-Path $localesDir 'en.toml'
$zh = Read-Catalog $zhPath
$en = Read-Catalog $enPath

$onlyZh = @($zh.Keys | Where-Object { -not $en.Contains($_) })
$onlyEn = @($en.Keys | Where-Object { -not $zh.Contains($_) })
foreach ($k in $onlyZh) { Add-Problem "en.toml 缺少 key：$k" }
foreach ($k in $onlyEn) { Add-Problem "zh-TW.toml 缺少 key：$k" }
foreach ($k in $zh.Keys) {
    if ([string]::IsNullOrWhiteSpace($zh[$k])) { Add-Problem "zh-TW.toml 空字串：$k" }
    if ($en.Contains($k)) {
        if ([string]::IsNullOrWhiteSpace($en[$k])) { Add-Problem "en.toml 空字串：$k" }
        $pz = Get-PlaceholderText $zh[$k]
        $pe = Get-PlaceholderText $en[$k]
        if ($pz -ne $pe) { Add-Problem "佔位符不一致：$k（zh-TW=[$pz] en=[$pe]）" }
    }
}
$knownPrefixes = @(@($zh.Keys) + @($en.Keys) | ForEach-Object { $_.Split('.')[0] } | Sort-Object -Unique)

# ---- 2 與 3. 掃描 apps/**/*.rs ----
# 以單一正規式逐個切出：註解、字串、字元字面值、#[cfg(test)]／#[test] 標記、大括號與分號。
# 字串與註解先被切走，所以字串裡的 { } 與註解裡的引號都不會干擾大括號計數。
$tokenSrc = @'
(?<lc>//[^\n]*)|(?<bc>/\*[\s\S]*?\*/)|(?<rs>\br(?<h>#*)"[\s\S]*?"\k<h>)|(?<s>b?"(?:\\[\s\S]|[^"\\])*")|(?<ch>'(?:\\u\{[^}]*\}|\\.|[^'\\\n])')|(?<ta>\#\[\s*(?:cfg\s*\(\s*test\s*\)|test)\s*\])|(?<br>[{};])
'@
$tokenRx = [regex]::new($tokenSrc.Trim())
$cjkRx = [regex]'[　-〿぀-ヿ㐀-䶿一-鿿豈-﫿＀-￯]'
$keyRx = [regex]'^[a-z][a-z0-9_]*(\.[a-z0-9_]+)+$'
$callRx = [regex]'\b(?:t|tr|t_args|tr_args)\s*\(\s*$'

function Get-NewlineCount([string]$s) {
    return ($s.Length - $s.Replace("`n", '').Length)
}

$rsFiles = Get-ChildItem -LiteralPath $appsDir -Recurse -Filter '*.rs' -File |
    Where-Object { $_.Name -notlike '*_tests.rs' -and $_.FullName -notmatch '[\\/]tests[\\/]' } |
    Sort-Object FullName

$hits = [System.Collections.Generic.List[object]]::new()   # 中文字面值（非測試）
$keyLits = [System.Collections.Generic.List[object]]::new() # 長得像 key 的字串或 t() 第一參數
$seenLiterals = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)

foreach ($f in $rsFiles) {
    $rel = Get-RelPath $f.FullName
    $text = [System.IO.File]::ReadAllText($f.FullName, $utf8)
    $lastEnd = 0
    $line = 1
    $depth = 0
    $testDepth = 0
    $pendingTest = $false

    foreach ($m in $tokenRx.Matches($text)) {
        $seg = $text.Substring($lastEnd, $m.Index - $lastEnd)
        $line += Get-NewlineCount $seg
        $tokLine = $line
        $tok = $m.Value
        $line += Get-NewlineCount $tok
        $lastEnd = $m.Index + $m.Length

        if ($m.Groups['lc'].Success -or $m.Groups['bc'].Success) { continue }
        if ($m.Groups['ta'].Success) { $pendingTest = $true; continue }
        if ($m.Groups['br'].Success) {
            switch ($tok) {
                '{' {
                    $depth++
                    if ($pendingTest -and $testDepth -eq 0) { $testDepth = $depth; $pendingTest = $false }
                }
                '}' {
                    if ($testDepth -gt 0 -and $depth -eq $testDepth) { $testDepth = 0 }
                    $depth--
                }
                ';' { $pendingTest = $false }
            }
            continue
        }
        if ($m.Groups['ch'].Success) { continue }
        if (-not ($m.Groups['s'].Success -or $m.Groups['rs'].Success)) { continue }

        # 取出字串內容（不解碼跳脫字元；登記清單比對的也是原始寫法）
        $q = $tok.IndexOf('"')
        $tail = if ($m.Groups['rs'].Success) { 1 + $m.Groups['h'].Length } else { 1 }
        $content = $tok.Substring($q + 1, $tok.Length - $q - 1 - $tail)
        $inTest = $testDepth -gt 0
        $isCallArg = $seg -match $callRx.ToString()

        # 測試程式刻意用不存在的 key 驗證後備行為（例如 no.such.key），所以缺 key 只檢查正式程式碼。
        if ($isCallArg -and -not $inTest) {
            $keyLits.Add([pscustomobject]@{ File = $rel; Line = $tokLine; Key = $content; Call = $true })
        }
        elseif ((-not $inTest) -and $content -match $keyRx.ToString()) {
            if ($knownPrefixes -contains $content.Split('.')[0]) {
                $keyLits.Add([pscustomobject]@{ File = $rel; Line = $tokLine; Key = $content; Call = $false })
            }
        }
        # 「未直接引用」的判斷含測試程式（測試也會用到 key）
        if ($content -match $keyRx.ToString() -or $isCallArg) { [void]$seenLiterals.Add($content) }

        if ((-not $inTest) -and $cjkRx.IsMatch($content)) {
            $hits.Add([pscustomobject]@{ File = $rel; Line = $tokLine; Text = $content })
        }
    }
}

# 呼叫位置（t／tr 第一參數）若不是 key 格式，也是錯誤（例如直接傳中文）
foreach ($k in $keyLits) {
    if (-not $keyRx.IsMatch($k.Key)) {
        if ($k.Call) { Add-Problem "$($k.File):$($k.Line) t()／tr() 第一參數不是 key 格式：`"$($k.Key)`"" }
        continue
    }
    $inZh = $zh.Contains($k.Key)
    $inEn = $en.Contains($k.Key)
    if (-not $inZh -or -not $inEn) {
        $where = @(if (-not $inZh) { 'zh-TW' }; if (-not $inEn) { 'en' }) -join '、'
        Add-Problem "$($k.File):$($k.Line) 缺 key：$($k.Key)（$where 沒有）"
    }
}

# ---- 登記清單 ----
$allow = [System.Collections.Generic.List[object]]::new()
if (Test-Path -LiteralPath $allowPath) {
    $n = 0
    foreach ($line in [System.IO.File]::ReadAllLines($allowPath, $utf8)) {
        $n++
        $t = $line.Trim()
        if ($t -eq '' -or $t.StartsWith('#')) { continue }
        $parts = $t -split '\|', 4
        if ($parts.Count -ne 4) { Add-Problem "$(Get-RelPath $allowPath):$n 格式應為 路徑 | 字面值 | 類別 | 原因"; continue }
        $kind = $parts[2].Trim()
        if ($kind -notin @('intentional', 'pending')) {
            Add-Problem "$(Get-RelPath $allowPath):$n 類別只能是 intentional（刻意保留）或 pending（待遷移）"
            continue
        }
        $allow.Add([pscustomobject]@{
            Path = $parts[0].Trim(); Literal = $parts[1].Trim(); Kind = $kind; Reason = $parts[3].Trim(); Used = 0; Line = $n
        })
    }
}

$unregistered = [System.Collections.Generic.List[object]]::new()
$registered = [System.Collections.Generic.List[object]]::new()
foreach ($h in $hits) {
    $lit = $h.Text.Trim()
    $entry = @($allow | Where-Object { $_.Path -eq $h.File -and $_.Literal -eq $lit })[0]
    if ($null -eq $entry) { $entry = @($allow | Where-Object { $_.Path -eq $h.File -and $_.Literal -eq '*' })[0] }
    if ($null -eq $entry) { $unregistered.Add($h); continue }
    $entry.Used++
    $registered.Add([pscustomobject]@{ File = $h.File; Line = $h.Line; Text = $h.Text; Kind = $entry.Kind; Reason = $entry.Reason })
}
foreach ($e in $allow) {
    if ($e.Used -eq 0) { $script:warnings.Add("$(Get-RelPath $allowPath):$($e.Line) 登記項目沒有對上任何字面值（已過期？）：$($e.Path) | $($e.Literal)") }
}
foreach ($u in $unregistered) { Add-Problem "$($u.File):$($u.Line) 未登記的中文字面值：`"$($u.Text.Trim())`"" }

$pending = @($registered | Where-Object { $_.Kind -eq 'pending' })
$intentional = @($registered | Where-Object { $_.Kind -eq 'intentional' })
if ($Strict) {
    foreach ($p in $pending) { Add-Problem "$($p.File):$($p.Line) 待遷移（-Strict）：`"$($p.Text.Trim())`"" }
}

# 只出現在程式註解或測試以外的 key，沒有被字串直接引用到的，可能是動態組出來的（例如 tool.prim_<名稱>.label）。
$unusedKeys = @($zh.Keys | Where-Object { -not $seenLiterals.Contains($_) })

# ---- 報告 ----
Write-Host '== 1. 翻譯檔一致性（zh-TW ↔ en）'
Write-Host "   key 數：zh-TW $($zh.Count)、en $($en.Count)"

Write-Host '== 2. 程式端 key 引用'
$keyProblems = @($script:errors | Where-Object { $_ -like '*缺 key*' -or $_ -like '*不是 key 格式*' })
Write-Host "   引用 $(@($keyLits | Where-Object { $_.Key -match $keyRx.ToString() }).Count) 處；缺 key $($keyProblems.Count) 處"
if ($ShowAll) {
    Write-Host "   未直接引用到的 key：$($unusedKeys.Count) 個（含動態組出的，僅供參考）"
    foreach ($k in $unusedKeys) { Write-Host "     - $k" }
}
else {
    Write-Host "   未直接引用到的 key：$($unusedKeys.Count) 個（加 -ShowAll 列出，動態組出的 key 也會列）"
}

Write-Host "== 3. 殘留中文字面值（apps/**，排除註解、#[cfg(test)]、*_tests.rs、tests/）"
Write-Host "   未登記：$($unregistered.Count) 筆"
Write-Host "   已登記：$($registered.Count) 筆（刻意保留 $($intentional.Count)、待遷移 $($pending.Count)）"
if ($pending.Count -gt 0) {
    Write-Host '   待遷移位置：'
    foreach ($g in ($pending | Group-Object File)) {
        Write-Host "     $($g.Name)：$($g.Count) 筆"
        if ($ShowAll) { foreach ($p in $g.Group) { Write-Host "       L$($p.Line) `"$($p.Text.Trim())`"" } }
    }
}
if ($ShowAll -and $intentional.Count -gt 0) {
    Write-Host '   刻意保留：'
    foreach ($p in $intentional) { Write-Host "     $($p.File):$($p.Line) `"$($p.Text.Trim())`"  — $($p.Reason)" }
}

if ($script:warnings.Count -gt 0) {
    Write-Host '== 警告'
    foreach ($w in $script:warnings) { Write-Host "   $w" }
}

if ($script:errors.Count -gt 0) {
    Write-Host "== 失敗：$($script:errors.Count) 項"
    foreach ($e in $script:errors) { Write-Host "   $e" }
    exit 1
}
Write-Host '== 通過'
exit 0
