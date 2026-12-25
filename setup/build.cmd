@echo off
rem Builds HeatwaveSetup.exe here with the compiler of Windows' own .NET Framework.
setlocal
cd /d "%~dp0"
set NET=%WINDIR%\Microsoft.NET\Framework64\v4.0.30319
"%NET%\csc.exe" /nologo /target:winexe /platform:x64 /optimize+ /out:HeatwaveSetup.exe /win32icon:..\launcher\art\heatwave.ico /win32manifest:..\launcher\app.manifest ^
  /resource:Window.xaml,Window.xaml /resource:..\launcher\art\heatwave.ico,heatwave.ico /resource:..\launcher\art\logo.png,logo.png ^
  /r:System.IO.Compression.dll /r:System.IO.Compression.FileSystem.dll ^
  /lib:"%NET%\WPF" /r:PresentationFramework.dll /r:PresentationCore.dll /r:WindowsBase.dll /r:System.Xaml.dll Setup.cs ..\launcher\Files.cs
