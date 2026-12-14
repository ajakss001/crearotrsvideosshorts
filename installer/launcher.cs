using System;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Windows.Forms;

namespace ShortCutStudioLauncher
{
    internal static class Program
    {
        [STAThread]
        private static int Main(string[] args)
        {
            string baseDir = AppDomain.CurrentDomain.BaseDirectory;
            string pythonw = Path.Combine(baseDir, ".venv", "Scripts", "pythonw.exe");
            string desktopPy = Path.Combine(baseDir, "desktop.py");
            string ffmpegExe = Path.Combine(baseDir, "bin", "ffmpeg", "ffmpeg.exe");
            string uvicornPkg = Path.Combine(baseDir, ".venv", "Lib", "site-packages", "uvicorn");
            string installBat = Path.Combine(baseDir, "install.bat");
            string errLog = Path.Combine(baseDir, "work", "launcher_error.log");
            string appLog = Path.Combine(baseDir, "work", "app.log");

            if (!File.Exists(desktopPy))
            {
                MessageBox.Show(
                    "Не найден файл desktop.py рядом с ShortCut Studio.exe.",
                    "ShortCut Studio",
                    MessageBoxButtons.OK,
                    MessageBoxIcon.Error
                );
                return 1;
            }

            // First run or incomplete setup -> run install.bat visibly once
            if (!File.Exists(pythonw) || !Directory.Exists(uvicornPkg) || !File.Exists(ffmpegExe))
            {
                if (!File.Exists(installBat))
                {
                    MessageBox.Show(
                        "Компоненты ещё не установлены и файл install.bat не найден.",
                        "ShortCut Studio",
                        MessageBoxButtons.OK,
                        MessageBoxIcon.Error
                    );
                    return 1;
                }

                try
                {
                    var setupPsi = new ProcessStartInfo
                    {
                        FileName = "cmd.exe",
                        Arguments = "/c \"\"" + installBat + "\"\"",
                        WorkingDirectory = baseDir,
                        UseShellExecute = true
                    };
                    Process.Start(setupPsi);
                    return 0;
                }
                catch (Exception ex)
                {
                    MessageBox.Show(
                        "Не удалось запустить установщик install.bat:\n" + ex.Message,
                        "ShortCut Studio",
                        MessageBoxButtons.OK,
                        MessageBoxIcon.Error
                    );
                    return 1;
                }
            }

            try
            {
                if (File.Exists(errLog))
                {
                    File.Delete(errLog);
                }
            }
            catch
            {
                // Ignore stale log cleanup errors
            }

            try
            {
                var psi = new ProcessStartInfo
                {
                    FileName = pythonw,
                    Arguments = "\"" + desktopPy + "\"",
                    WorkingDirectory = baseDir,
                    UseShellExecute = false,
                    CreateNoWindow = true
                };

                Process proc = Process.Start(psi);
                if (proc == null)
                {
                    MessageBox.Show(
                        "Не удалось запустить ShortCut Studio.",
                        "ShortCut Studio",
                        MessageBoxButtons.OK,
                        MessageBoxIcon.Error
                    );
                    return 1;
                }

                // Wait briefly to catch immediate startup failures cleanly
                if (proc.WaitForExit(2500) && proc.ExitCode != 0)
                {
                    string details = "Проверьте окружение .venv и повторите запуск.";
                    try
                    {
                        string logFile = File.Exists(errLog) ? errLog : (File.Exists(appLog) ? appLog : null);
                        if (logFile != null)
                        {
                            string raw = File.ReadAllText(logFile, Encoding.UTF8);
                            if (!string.IsNullOrWhiteSpace(raw))
                            {
                                details = raw.Length > 900 ? raw.Substring(raw.Length - 900) : raw;
                            }
                        }
                    }
                    catch
                    {
                    }

                    MessageBox.Show(
                        "Ошибка запуска ShortCut Studio:\n\n" + details,
                        "ShortCut Studio",
                        MessageBoxButtons.OK,
                        MessageBoxIcon.Error
                    );
                    return proc.ExitCode;
                }

                return 0;
            }
            catch (Exception ex)
            {
                MessageBox.Show(
                    "Ошибка запуска ShortCut Studio:\n" + ex.Message,
                    "ShortCut Studio",
                    MessageBoxButtons.OK,
                    MessageBoxIcon.Error
                );
                return 1;
            }
        }
    }
}
