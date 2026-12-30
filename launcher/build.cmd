@echo off
rem Builds Heatwave.exe here with the compiler of Windows' own .NET Framework. Copy it beside series-s.cmd.
setlocal
cd /d "%~dp0"
set NET=%WINDIR%\Microsoft.NET\Framework64\v4.0.30319
"%NET%\csc.exe" /nologo /target:winexe /platform:x64 /optimize+ /out:Heatwave.exe /win32icon:art\heatwave.ico /win32manifest:app.manifest ^
  /resource:Window.xaml,Window.xaml /resource:art\heatwave.ico,heatwave.ico /resource:art\logo.png,logo.png /resource:menu.tsv,menu.tsv /resource:keys.tsv,keys.tsv /resource:art\title.png,title.png /resource:art\scene.jpg,scene.jpg ^
  /lib:"%NET%\WPF" /r:PresentationFramework.dll /r:PresentationCore.dll /r:WindowsBase.dll /r:System.Xaml.dll /r:System.IO.Compression.dll /r:System.IO.Compression.FileSystem.dll /r:System.Management.dll Heatwave.cs Keys.cs Files.cs Memory.cs Pad.cs Nav.cs WingVInFeatures.cs BenchAdvisor.cs UpdatesPage.cs BenchReportWindow.cs BenchPad.cs
