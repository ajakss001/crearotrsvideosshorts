Set WshShell = CreateObject("WScript.Shell")
Set fso = CreateObject("Scripting.FileSystemObject")
appDir = fso.GetParentFolderName(WScript.ScriptFullName)
WshShell.CurrentDirectory = appDir

pythonwExe = appDir & "\.venv\Scripts\pythonw.exe"
desktopPy = appDir & "\desktop.py"

If fso.FileExists(pythonwExe) And fso.FileExists(appDir & "\bin\ffmpeg\ffmpeg.exe") Then
    WshShell.Run """" & pythonwExe & """ """ & desktopPy & """", 0, False
Else
    WshShell.Run """" & appDir & "\start.bat""", 1, False
End If
