@echo off
rem Windows launcher for xenia-shader-cc-py: CreateProcess cannot run a shebang
rem script, so -DXENIA_HOST_SHADER_CC points here on a Windows build host.
python "%~dp0xenia-shader-cc-py" %*
exit /b %ERRORLEVEL%
