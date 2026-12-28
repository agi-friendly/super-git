@echo off
setlocal
py -3 -I -B "%~dp0sealed_changes.py" %*
exit /b %errorlevel%
