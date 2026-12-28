@echo off
setlocal
py -3 -I -B "%~dp0workspace.py" %*
exit /b %errorlevel%
