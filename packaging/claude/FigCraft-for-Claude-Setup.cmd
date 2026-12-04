@echo off
rem FigCraft for Claude: double-click to set up Claude with FigCraft (packaging/claude/setup-windows.ps1,
rem carried below the marker line at the end). Windows may warn that it protected your PC: choose
rem More info, then Run anyway.
setlocal
powershell -NoProfile -ExecutionPolicy Bypass -Command "$f = '%~f0'; $s = [IO.File]::ReadAllText($f); $i = $s.IndexOf('#' + '#PS'); Invoke-Expression $s.Substring($i)"
echo.
pause
exit /b
##PS
