# ShortCut Studio - Fast Apple-Style Visual Updater (GitHub Sync)
param(
    [string]$AppDir = (Split-Path -Parent $PSScriptRoot)
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Net.Http
Add-Type -AssemblyName System.IO.Compression.FileSystem

[System.Net.ServicePointManager]::SecurityProtocol = [System.Net.SecurityProtocolType]::Tls12

# Hide only the parent console window so the WinForms dialog stays visible and crisp
try {
    Add-Type -Name NativeWin -Namespace ShortCutUpdater -MemberDefinition @'
        [DllImport("kernel32.dll")] public static extern IntPtr GetConsoleWindow();
        [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
'@
    $hwnd = [ShortCutUpdater.NativeWin]::GetConsoleWindow()
    if ($hwnd -ne [IntPtr]::Zero) { [void][ShortCutUpdater.NativeWin]::ShowWindow($hwnd, 0) }
} catch {}

Set-Location $AppDir

$RepoUrl = 'https://github.com/ajakss001/crearotrsvideosshorts.git'
$ZipUrl  = 'https://github.com/ajakss001/crearotrsvideosshorts/archive/refs/heads/main.zip'

# --- Build Apple-style Dark UI Form ---
$form = New-Object System.Windows.Forms.Form
$form.Text = 'ShortCut Studio — Обновление'
$form.Size = New-Object System.Drawing.Size(520, 260)
$form.StartPosition = 'CenterScreen'
$form.FormBorderStyle = 'FixedSingle'
$form.MaximizeBox = $false
$form.BackColor = [System.Drawing.Color]::FromArgb(14, 14, 16)
$form.ForeColor = [System.Drawing.Color]::FromArgb(245, 245, 247)
$form.Font = New-Object System.Drawing.Font('Segoe UI', 9.5)

$icoPath = Join-Path $AppDir 'frontend\favicon.ico'
if (Test-Path $icoPath) {
    try { $form.Icon = New-Object System.Drawing.Icon($icoPath) } catch {}
}

$logoBox = New-Object System.Windows.Forms.PictureBox
$logoBox.Location = New-Object System.Drawing.Point(24, 22)
$logoBox.Size = New-Object System.Drawing.Size(44, 44)
$logoBox.SizeMode = 'Zoom'
$pngPath = Join-Path $AppDir 'frontend\icon.png'
if (Test-Path $pngPath) {
    try { $logoBox.Image = [System.Drawing.Image]::FromFile($pngPath) } catch {}
}
$form.Controls.Add($logoBox)

$titleLbl = New-Object System.Windows.Forms.Label
$titleLbl.Location = New-Object System.Drawing.Point(80, 22)
$titleLbl.Size = New-Object System.Drawing.Size(280, 24)
$titleLbl.Text = 'ShortCut Studio'
$titleLbl.Font = New-Object System.Drawing.Font('Segoe UI Semibold', 13)
$titleLbl.ForeColor = [System.Drawing.Color]::FromArgb(245, 245, 247)
$form.Controls.Add($titleLbl)

$subLbl = New-Object System.Windows.Forms.Label
$subLbl.Location = New-Object System.Drawing.Point(80, 47)
$subLbl.Size = New-Object System.Drawing.Size(300, 18)
$subLbl.Text = 'Синхронизация с GitHub'
$subLbl.Font = New-Object System.Drawing.Font('Segoe UI', 9)
$subLbl.ForeColor = [System.Drawing.Color]::FromArgb(142, 142, 147)
$form.Controls.Add($subLbl)

$pctLbl = New-Object System.Windows.Forms.Label
$pctLbl.Location = New-Object System.Drawing.Point(390, 20)
$pctLbl.Size = New-Object System.Drawing.Size(102, 42)
$pctLbl.Text = '0%'
$pctLbl.TextAlign = 'MiddleRight'
$pctLbl.Font = New-Object System.Drawing.Font('Segoe UI Semibold', 22)
$pctLbl.ForeColor = [System.Drawing.Color]::FromArgb(245, 245, 247)
$form.Controls.Add($pctLbl)

$stageLbl = New-Object System.Windows.Forms.Label
$stageLbl.Location = New-Object System.Drawing.Point(24, 92)
$stageLbl.Size = New-Object System.Drawing.Size(468, 22)
$stageLbl.Text = 'Подготовка к обновлению...'
$stageLbl.Font = New-Object System.Drawing.Font('Segoe UI', 9.5)
$stageLbl.ForeColor = [System.Drawing.Color]::FromArgb(215, 215, 220)
$form.Controls.Add($stageLbl)

# Custom Apple monochrome progress bar
$script:progressPct = 0.0
$barPanel = New-Object System.Windows.Forms.Panel
$barPanel.Location = New-Object System.Drawing.Point(24, 122)
$barPanel.Size = New-Object System.Drawing.Size(468, 12)
$barPanel.BackColor = [System.Drawing.Color]::FromArgb(30, 30, 34)
$barPanel.Add_Paint({
    param($s, $e)
    $g = $e.Graphics
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $w = $s.Width
    $h = $s.Height
    $fillW = [int][Math]::Max(0, [Math]::Min($w, ($script:progressPct / 100.0) * $w))
    if ($fillW -gt 0) {
        $brush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(245, 245, 247))
        $g.FillRectangle($brush, 0, 0, $fillW, $h)
        $brush.Dispose()
    }
})
$form.Controls.Add($barPanel)

$detailLbl = New-Object System.Windows.Forms.Label
$detailLbl.Location = New-Object System.Drawing.Point(24, 144)
$detailLbl.Size = New-Object System.Drawing.Size(468, 20)
$detailLbl.Text = 'Ожидание...'
$detailLbl.Font = New-Object System.Drawing.Font('Segoe UI', 8.5)
$detailLbl.ForeColor = [System.Drawing.Color]::FromArgb(142, 142, 147)
$form.Controls.Add($detailLbl)

$btnLaunch = New-Object System.Windows.Forms.Button
$btnLaunch.Location = New-Object System.Drawing.Point(288, 178)
$btnLaunch.Size = New-Object System.Drawing.Size(204, 34)
$btnLaunch.Text = 'Запустить ShortCut Studio'
$btnLaunch.FlatStyle = 'Flat'
$btnLaunch.FlatAppearance.BorderSize = 0
$btnLaunch.BackColor = [System.Drawing.Color]::FromArgb(245, 245, 247)
$btnLaunch.ForeColor = [System.Drawing.Color]::FromArgb(0, 0, 0)
$btnLaunch.Font = New-Object System.Drawing.Font('Segoe UI Semibold', 9.5)
$btnLaunch.Visible = $false
$btnLaunch.Add_Click({
    $exe = Join-Path $AppDir 'ShortCut Studio.exe'
    if (Test-Path $exe) {
        Start-Process -FilePath $exe -WorkingDirectory $AppDir
    } else {
        $vbs = Join-Path $AppDir 'ShortCutStudio.vbs'
        if (Test-Path $vbs) { Start-Process -FilePath 'wscript.exe' -ArgumentList "`"$vbs`"" -WorkingDirectory $AppDir }
    }
    $form.Close()
})
$form.Controls.Add($btnLaunch)

$btnClose = New-Object System.Windows.Forms.Button
$btnClose.Location = New-Object System.Drawing.Point(176, 178)
$btnClose.Size = New-Object System.Drawing.Size(102, 34)
$btnClose.Text = 'Закрыть'
$btnClose.FlatStyle = 'Flat'
$btnClose.FlatAppearance.BorderColor = [System.Drawing.Color]::FromArgb(58, 58, 62)
$btnClose.BackColor = [System.Drawing.Color]::FromArgb(24, 24, 28)
$btnClose.ForeColor = [System.Drawing.Color]::FromArgb(215, 215, 220)
$btnClose.Visible = $false
$btnClose.Add_Click({ $form.Close() })
$form.Controls.Add($btnClose)

function Set-Progress([double]$pct, [string]$stage, [string]$detail) {
    $script:progressPct = [Math]::Max(0, [Math]::Min(100, $pct))
    $pctLbl.Text = "$([int][Math]::Round($script:progressPct))%"
    $stageLbl.Text = $stage
    $detailLbl.Text = $detail
    $barPanel.Invalidate()
    [System.Windows.Forms.Application]::DoEvents()
}

$form.Add_Shown({
    $form.Activate()
    [System.Windows.Forms.Application]::DoEvents()

    try {
        $updatedViaGit = $false
        $gitCmd = Get-Command git -ErrorAction SilentlyContinue
        if ($gitCmd -and (Test-Path (Join-Path $AppDir '.git'))) {
            Set-Progress 15 'Быстрая синхронизация через Git...' 'Проверка изменений на GitHub...'
            $p1 = Start-Process -FilePath 'git' -ArgumentList 'fetch', '--depth', '1', 'origin', 'main' -WorkingDirectory $AppDir -NoNewWindow -PassThru -Wait
            if ($p1.ExitCode -eq 0) {
                Set-Progress 65 'Применение новых коммитов...' 'git reset --hard origin/main'
                $p2 = Start-Process -FilePath 'git' -ArgumentList 'reset', '--hard', 'origin/main' -WorkingDirectory $AppDir -NoNewWindow -PassThru -Wait
                if ($p2.ExitCode -eq 0) {
                    $updatedViaGit = $true
                }
            }
        }

        if (-not $updatedViaGit) {
            $tmpZip = Join-Path $env:TEMP 'shortscut_update.zip'
            $tmpDir = Join-Path $env:TEMP 'shortscut_update_dir'
            if (Test-Path $tmpZip) { Remove-Item $tmpZip -Force -ErrorAction SilentlyContinue }
            if (Test-Path $tmpDir) { Remove-Item $tmpDir -Recurse -Force -ErrorAction SilentlyContinue }

            Set-Progress 8 'Подключение к GitHub...' $ZipUrl

            $handler = New-Object System.Net.Http.HttpClientHandler
            $handler.AllowAutoRedirect = $true
            $client = New-Object System.Net.Http.HttpClient($handler)
            $client.Timeout = [TimeSpan]::FromMinutes(10)
            $client.DefaultRequestHeaders.UserAgent.ParseAdd('ShortCutStudio-Updater/1.0')

            $respTask = $client.GetAsync($ZipUrl, [System.Net.Http.HttpCompletionOption]::ResponseHeadersRead)
            while (-not $respTask.IsCompleted) {
                [System.Windows.Forms.Application]::DoEvents()
                Start-Sleep -Milliseconds 30
            }
            $resp = $respTask.GetAwaiter().GetResult()
            $resp.EnsureSuccessStatusCode() | Out-Null

            $totalBytes = $resp.Content.Headers.ContentLength
            $stream = $resp.Content.ReadAsStreamAsync().GetAwaiter().GetResult()
            $outStream = [System.IO.File]::Create($tmpZip)
            $buffer = New-Object byte[] 262144
            $downloaded = [long]0
            $sw = [System.Diagnostics.Stopwatch]::StartNew()
            $lastUi = [long]0

            try {
                while ($true) {
                    $readTask = $stream.ReadAsync($buffer, 0, $buffer.Length)
                    while (-not $readTask.IsCompleted) {
                        [System.Windows.Forms.Application]::DoEvents()
                        Start-Sleep -Milliseconds 15
                    }
                    $bytesRead = $readTask.GetAwaiter().GetResult()
                    if ($bytesRead -le 0) { break }
                    $outStream.Write($buffer, 0, $bytesRead)
                    $downloaded += $bytesRead

                    $now = $sw.ElapsedMilliseconds
                    if (($now - $lastUi) -ge 80) {
                        $lastUi = $now
                        $mb = [Math]::Round($downloaded / 1MB, 1)
                        $speed = if ($sw.Elapsed.TotalSeconds -gt 0.2) { [Math]::Round($mb / $sw.Elapsed.TotalSeconds, 1) } else { 0 }
                        if ($totalBytes -and $totalBytes -gt 0) {
                            $frac = $downloaded / [double]$totalBytes
                            $pct = 10.0 + ($frac * 62.0)
                            $totMb = [Math]::Round($totalBytes / 1MB, 1)
                            Set-Progress $pct 'Скачивание обновления с GitHub...' "$mb / $totMb МБ • $speed МБ/с"
                        } else {
                            # Smooth asymptotic progress against ~123 MB archive when Content-Length is omitted
                            $estFrac = [Math]::Min(0.96, $downloaded / (123.0 * 1MB))
                            $pct = 10.0 + ($estFrac * 62.0)
                            Set-Progress $pct 'Скачивание обновления с GitHub...' "$mb МБ скачано • $speed МБ/с"
                        }
                    }
                }
            } finally {
                $outStream.Dispose()
                $stream.Dispose()
                $resp.Dispose()
                $client.Dispose()
            }

            Set-Progress 74 'Быстрая распаковка архива...' 'Используется встроенный tar.exe...'
            New-Item -ItemType Directory -Path $tmpDir -Force | Out-Null
            $tarCmd = Get-Command tar.exe -ErrorAction SilentlyContinue
            if ($tarCmd) {
                $tp = Start-Process -FilePath $tarCmd.Source -ArgumentList '-xf', "`"$tmpZip`"", '-C', "`"$tmpDir`"" -NoNewWindow -PassThru -Wait
                if ($tp.ExitCode -ne 0) {
                    [System.IO.Compression.ZipFile]::ExtractToDirectory($tmpZip, $tmpDir)
                }
            } else {
                [System.IO.Compression.ZipFile]::ExtractToDirectory($tmpZip, $tmpDir)
            }

            Set-Progress 86 'Копирование новых файлов...' 'Сохраняем ваши видео, output и .venv...'
            $srcDir = (Get-ChildItem $tmpDir -Directory | Select-Object -First 1).FullName
            $ffmpegReady = Test-Path (Join-Path $AppDir 'bin\ffmpeg\ffmpeg.exe')
            $keep = @('.venv', 'bin', 'uploads', 'output', 'work', '.git')
            if ($ffmpegReady) { $keep += 'vendor' }

            $items = Get-ChildItem $srcDir -Force | Where-Object { $keep -notcontains $_.Name }
            $idx = 0
            $cnt = [Math]::Max(1, $items.Count)
            foreach ($item in $items) {
                $idx++
                $dest = Join-Path $AppDir $item.Name
                Copy-Item -Path $item.FullName -Destination $dest -Recurse -Force
                $pct = 86.0 + (($idx / [double]$cnt) * 8.0)
                Set-Progress $pct 'Копирование файлов...' $item.Name
            }

            Remove-Item $tmpZip -Force -ErrorAction SilentlyContinue
            Remove-Item $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
        }

        # Check dependencies only if requirements.txt changed
        $venvPy = Join-Path $AppDir '.venv\Scripts\python.exe'
        if (Test-Path $venvPy) {
            $reqFile = Join-Path $AppDir 'requirements.txt'
            $hashFile = Join-Path $AppDir '.venv\.req_hash'
            $needPip = $true
            if (Test-Path $reqFile) {
                $curHash = (Get-FileHash $reqFile -Algorithm SHA256).Hash
                if ((Test-Path $hashFile) -and ((Get-Content $hashFile -Raw).Trim() -eq $curHash)) {
                    $needPip = $false
                }
            }

            if ($needPip) {
                Set-Progress 95 'Обновление библиотек Python...' 'pip install -r requirements.txt'
                $pipProc = Start-Process -FilePath $venvPy -ArgumentList '-m', 'pip', 'install', '-r', 'requirements.txt', '--quiet' -WorkingDirectory $AppDir -NoNewWindow -PassThru -Wait
                if ($pipProc.ExitCode -eq 0 -and (Test-Path $reqFile)) {
                    Set-Content -Path $hashFile -Value $curHash -NoNewline
                }
            } else {
                Set-Progress 96 'Библиотеки актуальны' 'Пропуск pip install (requirements.txt не изменился)'
            }

            if (-not (Test-Path (Join-Path $AppDir 'bin\ffmpeg\ffmpeg.exe'))) {
                if (Test-Path (Join-Path $AppDir 'vendor\ffmpeg\ffmpeg-win64.zip.part001')) {
                    Set-Progress 98 'Распаковка встроенного FFmpeg...' 'installer\unpack_ffmpeg.py'
                    Start-Process -FilePath $venvPy -ArgumentList 'installer\unpack_ffmpeg.py' -WorkingDirectory $AppDir -NoNewWindow -PassThru -Wait | Out-Null
                }
            }
        }

        Set-Progress 100 'Обновление успешно завершено!' 'ShortCut Studio готов к запуску.'
        $btnLaunch.Visible = $true
        $btnClose.Visible = $true
    } catch {
        $stageLbl.Text = 'Ошибка обновления'
        $stageLbl.ForeColor = [System.Drawing.Color]::FromArgb(255, 69, 58)
        $detailLbl.Text = $_.Exception.Message
        $btnClose.Visible = $true
    }
})

[void]$form.ShowDialog()
