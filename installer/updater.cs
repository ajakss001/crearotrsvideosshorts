using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Http;
using System.Security.Cryptography;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using System.Web.Script.Serialization;
using System.Windows.Forms;

namespace ShortCutStudioUpdater
{
    internal sealed class ProgressPanel : Panel
    {
        public double Percent { get; set; }

        public ProgressPanel()
        {
            DoubleBuffered = true;
            BackColor = Color.FromArgb(30, 30, 34);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            base.OnPaint(e);
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            int w = ClientSize.Width;
            int h = ClientSize.Height;
            int fillW = (int)Math.Max(0, Math.Min(w, (Percent / 100.0) * w));
            if (fillW > 0)
            {
                using (var brush = new SolidBrush(Color.FromArgb(245, 245, 247)))
                {
                    g.FillRectangle(brush, 0, 0, fillW, h);
                }
            }
        }
    }

    internal sealed class UpdaterForm : Form
    {
        private readonly string _appDir;
        private readonly Label _pctLbl;
        private readonly Label _stageLbl;
        private readonly Label _detailLbl;
        private readonly ProgressPanel _bar;
        private readonly Button _btnLaunch;
        private readonly Button _btnClose;

        private const string RepoOwner = "ajakss001";
        private const string RepoName = "crearotrsvideosshorts";
        private const string Branch = "main";

        public UpdaterForm(string appDir)
        {
            _appDir = appDir;

            Text = "ShortCut Studio — Обновление";
            ClientSize = new Size(520, 232);
            StartPosition = FormStartPosition.CenterScreen;
            FormBorderStyle = FormBorderStyle.FixedSingle;
            MaximizeBox = false;
            BackColor = Color.FromArgb(14, 14, 16);
            ForeColor = Color.FromArgb(245, 245, 247);
            Font = new Font("Segoe UI", 9.5f);

            try
            {
                Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
            }
            catch
            {
            }

            var logoBox = new PictureBox
            {
                Location = new Point(24, 22),
                Size = new Size(44, 44),
                SizeMode = PictureBoxSizeMode.Zoom,
            };
            string pngPath = Path.Combine(_appDir, "frontend", "icon.png");
            if (File.Exists(pngPath))
            {
                try { logoBox.Image = Image.FromFile(pngPath); } catch { }
            }
            Controls.Add(logoBox);

            Controls.Add(new Label
            {
                Location = new Point(80, 22),
                Size = new Size(280, 24),
                Text = "ShortCut Studio",
                Font = new Font("Segoe UI Semibold", 13f),
                ForeColor = Color.FromArgb(245, 245, 247),
            });

            Controls.Add(new Label
            {
                Location = new Point(80, 47),
                Size = new Size(300, 18),
                Text = "Быстрая синхронизация с GitHub",
                Font = new Font("Segoe UI", 9f),
                ForeColor = Color.FromArgb(142, 142, 147),
            });

            _pctLbl = new Label
            {
                Location = new Point(386, 20),
                Size = new Size(110, 42),
                Text = "0%",
                TextAlign = ContentAlignment.MiddleRight,
                Font = new Font("Segoe UI Semibold", 22f),
                ForeColor = Color.FromArgb(245, 245, 247),
            };
            Controls.Add(_pctLbl);

            _stageLbl = new Label
            {
                Location = new Point(24, 92),
                Size = new Size(472, 22),
                Text = "Подготовка к обновлению...",
                Font = new Font("Segoe UI", 9.5f),
                ForeColor = Color.FromArgb(220, 220, 225),
            };
            Controls.Add(_stageLbl);

            _bar = new ProgressPanel
            {
                Location = new Point(24, 122),
                Size = new Size(472, 12),
            };
            Controls.Add(_bar);

            _detailLbl = new Label
            {
                Location = new Point(24, 144),
                Size = new Size(472, 20),
                Text = "Проверка состояния...",
                Font = new Font("Segoe UI", 8.5f),
                ForeColor = Color.FromArgb(142, 142, 147),
            };
            Controls.Add(_detailLbl);

            _btnLaunch = new Button
            {
                Location = new Point(292, 178),
                Size = new Size(204, 34),
                Text = "Запустить ShortCut Studio",
                FlatStyle = FlatStyle.Flat,
                BackColor = Color.FromArgb(245, 245, 247),
                ForeColor = Color.Black,
                Font = new Font("Segoe UI Semibold", 9.5f),
                Visible = false,
            };
            _btnLaunch.FlatAppearance.BorderSize = 0;
            _btnLaunch.Click += (s, e) =>
            {
                string exe = Path.Combine(_appDir, "ShortCut Studio.exe");
                if (File.Exists(exe))
                {
                    Process.Start(new ProcessStartInfo { FileName = exe, WorkingDirectory = _appDir });
                }
                Close();
            };
            Controls.Add(_btnLaunch);

            _btnClose = new Button
            {
                Location = new Point(180, 178),
                Size = new Size(102, 34),
                Text = "Закрыть",
                FlatStyle = FlatStyle.Flat,
                BackColor = Color.FromArgb(24, 24, 28),
                ForeColor = Color.FromArgb(215, 215, 220),
                Visible = false,
            };
            _btnClose.FlatAppearance.BorderColor = Color.FromArgb(58, 58, 62);
            _btnClose.Click += (s, e) => Close();
            Controls.Add(_btnClose);

            Shown += async (s, e) => await RunUpdateAsync();
        }

        private void SetUi(double pct, string stage, string detail)
        {
            if (InvokeRequired)
            {
                BeginInvoke(new Action(() => SetUi(pct, stage, detail)));
                return;
            }
            double clamped = Math.Max(0, Math.Min(100, pct));
            _bar.Percent = clamped;
            _bar.Invalidate();
            _pctLbl.Text = ((int)Math.Round(clamped)) + "%";
            _stageLbl.Text = stage;
            _detailLbl.Text = detail;
        }

        private async Task RunUpdateAsync()
        {
            try
            {
                await Task.Run(() => ExecuteSync());
                SetUi(100, "Обновление успешно завершено!", "ShortCut Studio готов к запуску.");
                _btnLaunch.Visible = true;
                _btnClose.Visible = true;
            }
            catch (Exception ex)
            {
                _stageLbl.Text = "Ошибка обновления";
                _stageLbl.ForeColor = Color.FromArgb(255, 69, 58);
                _detailLbl.Text = ex.Message;
                _btnClose.Visible = true;
            }
        }

        private void ExecuteSync()
        {
            ServicePointManager.SecurityProtocol = SecurityProtocolType.Tls12;
            ServicePointManager.DefaultConnectionLimit = 12;

            bool gitSynced = false;
            if (Directory.Exists(Path.Combine(_appDir, ".git")))
            {
                try
                {
                    SetUi(15, "Быстрая синхронизация через Git...", "Проверка новых коммитов...");
                    if (RunProc("git", "fetch --depth 1 origin main") == 0)
                    {
                        SetUi(65, "Применение обновлений...", "git reset --hard origin/main");
                        if (RunProc("git", "reset --hard origin/main") == 0)
                        {
                            gitSynced = true;
                        }
                    }
                }
                catch
                {
                    gitSynced = false;
                }
            }

            if (!gitSynced)
            {
                DeltaSyncFromGitHub();
            }

            // Post-update dependency & FFmpeg check
            string venvPy = Path.Combine(_appDir, ".venv", "Scripts", "python.exe");
            if (File.Exists(venvPy))
            {
                string reqPath = Path.Combine(_appDir, "requirements.txt");
                string hashFile = Path.Combine(_appDir, ".venv", ".req_hash");
                bool needPip = true;
                string curHash = "";

                if (File.Exists(reqPath))
                {
                    using (var sha = SHA256.Create())
                    {
                        byte[] h = sha.ComputeHash(File.ReadAllBytes(reqPath));
                        curHash = BitConverter.ToString(h).Replace("-", "").ToLowerInvariant();
                    }
                    if (File.Exists(hashFile) && File.ReadAllText(hashFile).Trim().Equals(curHash, StringComparison.OrdinalIgnoreCase))
                    {
                        needPip = false;
                    }
                }

                if (needPip)
                {
                    SetUi(93, "Обновление библиотек Python...", "pip install -r requirements.txt");
                    if (RunProc(venvPy, "-m pip install -r requirements.txt --quiet") == 0 && !string.IsNullOrEmpty(curHash))
                    {
                        File.WriteAllText(hashFile, curHash);
                    }
                }
                else
                {
                    SetUi(95, "Зависимости актуальны", "Все библиотеки уже установлены");
                }

                string ffmpegExe = Path.Combine(_appDir, "bin", "ffmpeg", "ffmpeg.exe");
                string vendorPart = Path.Combine(_appDir, "vendor", "ffmpeg", "ffmpeg-win64.zip.part001");
                if (!File.Exists(ffmpegExe) && File.Exists(vendorPart))
                {
                    SetUi(97, "Установка встроенного FFmpeg...", "installer\\unpack_ffmpeg.py");
                    RunProc(venvPy, "installer\\unpack_ffmpeg.py");
                }
            }
        }

        private void DeltaSyncFromGitHub()
        {
            SetUi(8, "Получение списка файлов с GitHub...", "Анализ изменений (Delta-Sync)");

            var handler = new HttpClientHandler
            {
                AutomaticDecompression = DecompressionMethods.GZip | DecompressionMethods.Deflate,
                AllowAutoRedirect = true,
            };

            using (var client = new HttpClient(handler))
            {
                client.Timeout = TimeSpan.FromMinutes(3);
                client.DefaultRequestHeaders.UserAgent.ParseAdd("ShortCutStudio-Updater/2.0");

                string treeUrl = string.Format(
                    "https://api.github.com/repos/{0}/{1}/git/trees/{2}?recursive=1",
                    RepoOwner, RepoName, Branch
                );
                string json = client.GetStringAsync(treeUrl).GetAwaiter().GetResult();

                var serializer = new JavaScriptSerializer { MaxJsonLength = 32 * 1024 * 1024 };
                var root = serializer.Deserialize<Dictionary<string, object>>(json);
                var treeArr = root["tree"] as System.Collections.ArrayList;
                if (treeArr == null || treeArr.Count == 0)
                {
                    throw new InvalidOperationException("Пустое дерево репозитория GitHub.");
                }

                bool ffmpegReady = File.Exists(Path.Combine(_appDir, "bin", "ffmpeg", "ffmpeg.exe"));
                var keepRoots = new HashSet<string>(StringComparer.OrdinalIgnoreCase)
                {
                    ".venv", "bin", "uploads", "output", "work", ".git"
                };
                if (ffmpegReady)
                {
                    keepRoots.Add("vendor");
                }

                var toDownload = new List<Tuple<string, long>>();
                int totalChecked = 0;

                foreach (object itemObj in treeArr)
                {
                    var item = itemObj as Dictionary<string, object>;
                    if (item == null) continue;
                    if (!"blob".Equals(Convert.ToString(item["type"]))) continue;

                    string relPath = Convert.ToString(item["path"]);
                    if (string.IsNullOrEmpty(relPath)) continue;

                    string topSeg = relPath.Split('/')[0];
                    if (keepRoots.Contains(topSeg)) continue;

                    totalChecked++;
                    string sha = Convert.ToString(item["sha"]);
                    long size = item.ContainsKey("size") ? Convert.ToInt64(item["size"]) : 0;

                    string localPath = Path.Combine(_appDir, relPath.Replace('/', Path.DirectorySeparatorChar));
                    if (!LocalMatchesGitBlobSha(localPath, sha))
                    {
                        toDownload.Add(Tuple.Create(relPath, size));
                    }
                }

                if (toDownload.Count == 0)
                {
                    SetUi(92, "У вас уже последняя версия!", string.Format("Проверено {0} файлов — изменений нет", totalChecked));
                    return;
                }

                long totalBytes = Math.Max(1, toDownload.Sum(x => Math.Max(1024, x.Item2)));
                long doneBytes = 0;
                int doneFiles = 0;
                int totalFiles = toDownload.Count;
                var sw = Stopwatch.StartNew();

                SetUi(15, string.Format("Скачивание обновлений ({0} файлов)...", totalFiles), "Многопоточная загрузка...");

                using (var sem = new SemaphoreSlim(6))
                {
                    var tasks = toDownload.Select(async entry =>
                    {
                        await sem.WaitAsync();
                        try
                        {
                            string relPath = entry.Item1;
                            string escapedPath = string.Join("/", relPath.Split('/').Select(Uri.EscapeDataString));
                            string rawUrl = string.Format(
                                "https://raw.githubusercontent.com/{0}/{1}/{2}/{3}",
                                RepoOwner, RepoName, Branch, escapedPath
                            );

                            byte[] data = await client.GetByteArrayAsync(rawUrl);
                            string destPath = Path.Combine(_appDir, relPath.Replace('/', Path.DirectorySeparatorChar));
                            string destDir = Path.GetDirectoryName(destPath);
                            if (!string.IsNullOrEmpty(destDir))
                            {
                                Directory.CreateDirectory(destDir);
                            }

                            if (relPath.Equals("Updater.exe", StringComparison.OrdinalIgnoreCase))
                            {
                                File.WriteAllBytes(destPath + ".new", data);
                            }
                            else
                            {
                                File.WriteAllBytes(destPath, data);
                            }

                            long curDoneB = Interlocked.Add(ref doneBytes, Math.Max(1024, entry.Item2));
                            int curDoneF = Interlocked.Increment(ref doneFiles);
                            double pct = 15.0 + Math.Min(1.0, (double)curDoneB / totalBytes) * 75.0;
                            double mb = curDoneB / (1024.0 * 1024.0);
                            double secs = Math.Max(0.2, sw.Elapsed.TotalSeconds);
                            double spd = mb / secs;
                            SetUi(
                                pct,
                                string.Format("Загрузка ({0} / {1} файлов)...", curDoneF, totalFiles),
                                string.Format("{0} • {1:F1} МБ/с", relPath, spd)
                            );
                        }
                        finally
                        {
                            sem.Release();
                        }
                    }).ToArray();

                    Task.WhenAll(tasks).GetAwaiter().GetResult();
                }
            }
        }

        private static bool LocalMatchesGitBlobSha(string localPath, string expectedSha)
        {
            if (!File.Exists(localPath) || string.IsNullOrEmpty(expectedSha)) return false;
            try
            {
                byte[] raw = File.ReadAllBytes(localPath);
                if (ComputeGitBlobSha(raw).Equals(expectedSha, StringComparison.OrdinalIgnoreCase))
                {
                    return true;
                }
                // Check LF-normalized bytes for text files checked out with CRLF on Windows
                if (raw.Length < 4 * 1024 * 1024 && !IsLikelyBinary(raw))
                {
                    string txt = Encoding.UTF8.GetString(raw).Replace("\r\n", "\n");
                    byte[] lfBytes = Encoding.UTF8.GetBytes(txt);
                    if (ComputeGitBlobSha(lfBytes).Equals(expectedSha, StringComparison.OrdinalIgnoreCase))
                    {
                        return true;
                    }
                }
            }
            catch
            {
            }
            return false;
        }

        private static bool IsLikelyBinary(byte[] data)
        {
            int limit = Math.Min(data.Length, 2048);
            for (int i = 0; i < limit; i++)
            {
                if (data[i] == 0) return true;
            }
            return false;
        }

        private static string ComputeGitBlobSha(byte[] data)
        {
            byte[] header = Encoding.ASCII.GetBytes("blob " + data.Length + "\0");
            using (var sha1 = SHA1.Create())
            {
                sha1.TransformBlock(header, 0, header.Length, null, 0);
                sha1.TransformFinalBlock(data, 0, data.Length);
                return BitConverter.ToString(sha1.Hash).Replace("-", "").ToLowerInvariant();
            }
        }

        private int RunProc(string fileName, string arguments)
        {
            var psi = new ProcessStartInfo
            {
                FileName = fileName,
                Arguments = arguments,
                WorkingDirectory = _appDir,
                UseShellExecute = false,
                CreateNoWindow = true,
            };
            using (var p = Process.Start(psi))
            {
                p.WaitForExit();
                return p.ExitCode;
            }
        }
    }

    internal static class Program
    {
        [STAThread]
        private static void Main()
        {
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            string baseDir = AppDomain.CurrentDomain.BaseDirectory.TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar);
            Application.Run(new UpdaterForm(baseDir));
        }
    }
}
