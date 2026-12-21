# Yui: tự thử nhanh trên máy bạn (khoảng 15 giây, không cần model).
#
#   powershell -ExecutionPolicy Bypass -File scripts\thu-nhanh.ps1
#
# Tùy chọn:
#   -Model     thử thêm 1 yêu cầu cần Gemini (cần GEMINI_API_KEY)
#   -Gate      thử thêm cổng an toàn: Yui phải hỏi duyệt rồi tự hủy (chờ ~12 s)
#   -NoBuild   bỏ bước build
#
# Script tự mở một file nháp mới trong %TEMP%\yui-test, chỉ gõ vào file đó,
# lưu lại rồi so chữ trong file. Trong lúc chạy đừng chạm chuột hay phím.

param([switch]$Model, [switch]$Gate, [switch]$NoBuild)

# Not 'Stop': Windows PowerShell turns a program's stderr into errors.
$ErrorActionPreference = 'Continue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root
$results = New-Object System.Collections.Generic.List[object]

# Not $name: PowerShell scopes are dynamic, so the step blocks would see it.
function Step($label, [scriptblock]$body) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $ok = $false; $note = ''
    try { $r = & $body; $ok = ($r -ne $false) } catch { $note = $_.Exception.Message }
    $sw.Stop()
    $results.Add([pscustomobject]@{ 'Bước' = $label; 'Kết quả' = $(if ($ok) { 'OK' } else { 'LỖI' }); 'ms' = $sw.ElapsedMilliseconds; 'Ghi chú' = $note })
    $mark = if ($ok) { '✓' } else { '✗' }
    Write-Host ("{0} {1,-42} {2,6} ms  {3}" -f $mark, $label, $sw.ElapsedMilliseconds, $note)
    return $ok
}

# 1. Build và test logic (vài giây nếu không đổi gì).
if (-not $NoBuild) {
    Step 'build yui.exe (release)' { cargo build --release -q -p yui-cli; $LASTEXITCODE -eq 0 } | Out-Null
}
Step 'test logic (yui-core, 50+ yêu cầu mẫu)' { cargo test -q -p yui-core 2>&1 | Out-Null; $LASTEXITCODE -eq 0 } | Out-Null
$yui = Join-Path $root 'target\release\yui.exe'
if (-not (Test-Path $yui)) { Write-Host "Chưa có $yui, chạy lại không kèm -NoBuild."; exit 1 }

# 2. File nháp mới.
$dir = Join-Path $env:TEMP 'yui-test'
New-Item -ItemType Directory -Force $dir | Out-Null
$name = 'yui-test-' + (Get-Date -Format 'HHmmss')
$file = Join-Path $dir "$name.txt"
[IO.File]::WriteAllText($file, '')
$log = Join-Path $dir 'log.jsonl'
Start-Process notepad $file
$opened = Step 'mở file nháp trong Notepad' {
    for ($i = 0; $i -lt 100; $i++) {
        if (Get-Process notepad -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle -like "*$name*" }) { return $true }
        Start-Sleep -Milliseconds 100
    }
    throw 'không thấy cửa sổ Notepad của file nháp'
}
if (-not $opened) { exit 1 }
Start-Sleep -Milliseconds 300

function Ask($req, [int]$want = 0) {
    $out = & $yui ask $req --target $name --log $log 2>&1 | Out-String
    if ($LASTEXITCODE -ne $want) { throw "exit ${LASTEXITCODE}: $($out.Trim() -split "`n" | Select-Object -Last 1)" }
    $true
}
function Content { ([IO.File]::ReadAllText($file, [Text.Encoding]::UTF8)) -replace "`r`n", "`n" }

# 3. Fast-path: gõ, phím, làm lại, lưu.
$line2 = 'Tiếng Việt: ắ ằ ẳ ẵ ặ, đường phố 😀'
Step 'gõ xin chào Việt Nam' { Ask 'gõ xin chào Việt Nam' } | Out-Null
Step 'bấm Enter' { Ask 'bấm Enter' } | Out-Null
Step 'gõ dấu tiếng Việt + emoji' { Ask "gõ $line2" } | Out-Null
Step 'bấm Enter' { Ask 'bấm Enter' } | Out-Null
Step 'làm lại (lặp bấm Enter)' { Ask 'làm lại' } | Out-Null
Step 'gõ dòng cuối' { Ask 'gõ dòng cuối' } | Out-Null
Step 'lưu (Ctrl+S)' { Ask 'lưu'; Start-Sleep -Milliseconds 400; $true } | Out-Null
$expect = "xin chào Việt Nam`n$line2`n`ndòng cuối"
Step 'chữ trong file khớp từng ký tự' {
    $got = Content
    if ($got -ne $expect) { throw "file có: [$got]" }
    $true
} | Out-Null

# 4. Model (tùy chọn).
if ($Model) {
    Step 'model: viết câu chào buổi sáng (Gemini)' {
        Ask 'xuống dòng rồi viết một câu chào buổi sáng ngắn'
        Ask 'lưu'; Start-Sleep -Milliseconds 400
        $got = Content
        if ($got.Length -le $expect.Length) { throw 'file không có thêm chữ' }
        $true
    } | Out-Null
}

# 5. Cổng an toàn (tùy chọn): không bấm Tab thì Yui phải hủy, chữ còn nguyên.
if ($Gate) {
    $before = Content
    Step 'cổng an toàn: xoá hết chữ (không duyệt)' {
        Ask 'xoá hết chữ trong file này' 1
        Ask 'lưu'; Start-Sleep -Milliseconds 400
        if ((Content) -ne $before) { throw 'chữ trong file đã bị đổi' }
        $true
    } | Out-Null
}

# 6. Đóng tab nháp (đã lưu nên không hỏi).
& $yui do 'press Ctrl+W' --target $name --no-log 2>&1 | Out-Null

$bad = @($results | Where-Object { $_.'Kết quả' -ne 'OK' }).Count
Write-Host ''
if ($bad -eq 0) {
    Write-Host "Tất cả $($results.Count) bước OK." -ForegroundColor Green
} else {
    Write-Host "$bad / $($results.Count) bước LỖI. File nháp: $file, log: $log" -ForegroundColor Red
}
exit $bad
