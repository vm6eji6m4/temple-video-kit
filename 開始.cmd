@echo off
rem Double-click this file. It opens a window in the right folder, so the AI's commands work.
rem ASCII only on purpose: Chinese text is printed by vkit.exe (or PowerShell below), so it never turns into garbage.
setlocal EnableExtensions DisableDelayedExpansion
title temple-video-kit
pushd "%~dp0"
if not exist "%~dp0vkit.exe" goto missing
set "PATH=%~dp0;%PATH%"
set "NoDefaultCurrentDirectoryInExePath="
rem Missing ffmpeg: asks first, downloads only after the user types Y.
if not defined VKIT_FFMPEG_DIR if not exist "%~dp0ffmpeg\bin\ffmpeg.exe" "%~dp0vkit.exe" get-ffmpeg
echo.
"%~dp0vkit.exe" check --start
echo.
"%ComSpec%" /d /k
exit /b

:missing
echo vkit.exe not found. Please extract the zip file first.
rem The next line only prints the same message in Chinese.
powershell -NoProfile -Command "[regex]::Unescape('\n\u627e\u4e0d\u5230 vkit.exe\u3002\u6700\u5e38\u898b\u7684\u539f\u56e0\uff1a\u9084\u6c92\u89e3\u58d3\u7e2e\u3002\n\n1. \u95dc\u6389\u9019\u500b\u8996\u7a97\u3002\n2. \u5728\u4e0b\u8f09\u56de\u4f86\u7684 zip \u6a94\u4e0a\u6309\u53f3\u9375\uff0c\u9078\u300c\u89e3\u58d3\u7e2e\u5168\u90e8\u300d\u3002\n3. \u6253\u958b\u89e3\u58d3\u7e2e\u51fa\u4f86\u7684\u8cc7\u6599\u593e\uff0c\u518d\u9ede\u5169\u4e0b\u300c\u958b\u59cb.cmd\u300d\u3002\n\n\u5df2\u7d93\u89e3\u58d3\u7e2e\u4e86\u9084\u662f\u9019\u6a23\uff0c\u53ef\u80fd\u662f\u9632\u6bd2\u8edf\u9ad4\u628a vkit.exe \u6536\u8d70\u4e86\u3002\u5148\u4e0d\u8981\u95dc\u6389\u9632\u6bd2\uff0c\u628a\u9019\u6bb5\u8a71\u8cbc\u7d66\u4f60\u7684 AI\u3002\n')"
pause
exit /b 1
