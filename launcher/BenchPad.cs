// Virtual XInput gamepad driver for Heatwave benchmarks.
// Communicates with bin\plugins\heatwave-bench-pad.asi via named shared memory "Local\HeatwaveBenchPad".
// Compiled with Windows' .NET Framework 4 csc.exe (C# 5 compatible).
using System;
using System.IO;
using System.IO.MemoryMappedFiles;
using System.Threading;

namespace Heatwave
{
    sealed partial class Launcher
    {
        const uint HWPD_MAGIC = 0x48575044;
        const ushort XINPUT_DPAD_RIGHT = 0x0008;
        const ushort XINPUT_A = 0x1000;
        const ushort XINPUT_X = 0x4000;
        const ushort XINPUT_Y = 0x8000;

        static MemoryMappedFile benchPadMmf;
        static MemoryMappedViewAccessor benchPadView;
        static uint benchPadSeq;
        static System.Windows.Threading.DispatcherTimer benchPadTimer;
        static string benchPadScene = "title";
        static int benchPadTick;
        static int benchPadGarageTick;
        static bool benchPadGarageGo;
        static long benchPadLogOffset;
        static int benchPadJumpTicks;
        static int benchPadSteerTicks;
        static short benchPadSteerX;
        static short benchPadAimRx;
        static short benchPadAimRy;

        static void EnsureBenchPadShm()
        {
            if (benchPadView != null) return;
            try
            {
                benchPadMmf = MemoryMappedFile.CreateOrOpen(@"Local\HeatwaveBenchPad", 32);
                benchPadView = benchPadMmf.CreateViewAccessor(0, 32);
            }
            catch { }
        }

        static void WriteVirtualPad(bool active, ushort buttons, byte lt, byte rt, short lx, short ly, short rx, short ry)
        {
            EnsureBenchPadShm();
            if (benchPadView == null) return;
            try
            {
                benchPadSeq++;
                benchPadView.Write(0, HWPD_MAGIC);
                benchPadView.Write(4, active ? (uint)1 : (uint)0);
                benchPadView.Write(8, buttons);
                benchPadView.Write(10, lt);
                benchPadView.Write(11, rt);
                benchPadView.Write(12, lx);
                benchPadView.Write(14, ly);
                benchPadView.Write(16, rx);
                benchPadView.Write(18, ry);
                benchPadView.Write(20, benchPadSeq);
            }
            catch { }
        }

        static void ReleaseVirtualPad()
        {
            WriteVirtualPad(false, 0, 0, 0, 0, 0, 0, 0);
            if (benchPadView != null)
            {
                try { benchPadView.Write(0, (uint)0); benchPadView.Write(4, (uint)0); } catch { }
            }
        }

        void StartVirtualBenchPad(string scenario)
        {
            StopVirtualBenchPad();
            benchPadScene = "title";
            benchPadTick = 0;
            benchPadGarageTick = 0;
            benchPadGarageGo = false;
            benchPadJumpTicks = 0;
            benchPadSteerTicks = 0;
            benchPadSteerX = 0;
            benchPadAimRx = 0;
            benchPadAimRy = 0;
            string viseLog = Path.Combine(home, "bin", "vise.log");
            benchPadLogOffset = GetFileLengthSafe(viseLog);
            EnsureBenchPadShm();

            // 60 Hz virtual XInput controller loop matching WingVIn's driver_pad() cadence
            benchPadTimer = new System.Windows.Threading.DispatcherTimer { Interval = TimeSpan.FromMilliseconds(16) };
            benchPadTimer.Tick += delegate
            {
                if (!running || benchCancel)
                {
                    StopVirtualBenchPad();
                    return;
                }
                benchPadTick++;

                // Poll vise.log every ~100ms cleanly (no 30 Hz file open thrashing during Combat)
                if (benchPadTick % 6 == 0 && File.Exists(viseLog))
                {
                    try
                    {
                        using (var fs = new FileStream(viseLog, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                        {
                            if (fs.Length < benchPadLogOffset) benchPadLogOffset = 0;
                            if (fs.Length > benchPadLogOffset)
                            {
                                fs.Seek(benchPadLogOffset, SeekOrigin.Begin);
                                using (var sr = new StreamReader(fs))
                                {
                                    string line;
                                    while ((line = sr.ReadLine()) != null)
                                    {
                                        if (line.IndexOf("[heatwave_bench] ACTIVE", StringComparison.OrdinalIgnoreCase) >= 0)
                                            benchPadScene = (scenario == "free_play" || scenario == "raw_no_fg") ? "passthrough" : "Garage";
                                        else if (line.IndexOf("SCENE start=Garage", StringComparison.OrdinalIgnoreCase) >= 0)
                                        { benchPadScene = "Garage"; benchPadGarageTick = 0; benchPadGarageGo = false; }
                                        else if (line.IndexOf("[heatwave_bench] GARAGE_GO", StringComparison.OrdinalIgnoreCase) >= 0)
                                            benchPadGarageGo = true;
                                        else if (line.IndexOf("SCENE start=Driving", StringComparison.OrdinalIgnoreCase) >= 0)
                                            benchPadScene = "Driving";
                                        else if (line.IndexOf("SCENE start=C4", StringComparison.OrdinalIgnoreCase) >= 0)
                                            benchPadScene = "C4";
                                        else if (line.IndexOf("SCENE start=Combat", StringComparison.OrdinalIgnoreCase) >= 0)
                                            benchPadScene = "Combat";
                                        else if (line.IndexOf("SCENE start=Escape", StringComparison.OrdinalIgnoreCase) >= 0)
                                            benchPadScene = "Escape";
                                        else if (line.IndexOf("[heatwave_bench] OBSTACLE_JUMP", StringComparison.OrdinalIgnoreCase) >= 0)
                                            benchPadJumpTicks = 12;
                                        else if (line.IndexOf("[heatwave_bench] OBSTACLE_STEER_LEFT", StringComparison.OrdinalIgnoreCase) >= 0)
                                        { benchPadSteerTicks = 30; benchPadSteerX = -26000; }
                                        else if (line.IndexOf("[heatwave_bench] OBSTACLE_STEER_RIGHT", StringComparison.OrdinalIgnoreCase) >= 0)
                                        { benchPadSteerTicks = 30; benchPadSteerX = 26000; }
                                        else if (line.IndexOf("[heatwave_bench] AIM ", StringComparison.OrdinalIgnoreCase) >= 0)
                                        {
                                            int ai = line.IndexOf("[heatwave_bench] AIM ", StringComparison.OrdinalIgnoreCase) + 21;
                                            string[] parts = line.Substring(ai).Trim().Split(new char[] { ' ' }, StringSplitOptions.RemoveEmptyEntries);
                                            short arx, ary;
                                            if (parts.Length >= 2 && short.TryParse(parts[0], out arx) && short.TryParse(parts[1], out ary))
                                            {
                                                // Smooth low-pass blend eliminates snappy overshoot.
                                                benchPadAimRx = (short)((benchPadAimRx + arx) / 2);
                                                benchPadAimRy = (short)((benchPadAimRy + ary) / 2);
                                            }
                                        }
                                    }
                                }
                                benchPadLogOffset = fs.Length;
                            }
                        }
                    }
                    catch { }
                }

                // In free play baseline, never override the user's real controller once in world.
                if (benchPadScene == "passthrough")
                {
                    ReleaseVirtualPad();
                    return;
                }

                // Title screen: keep pad[0] continuously connected so GTA VI never shows "CONTROLLER DISCONNECTED"
                if (benchPadScene == "title")
                {
                    bool pressA = (benchPadTick >= 180) && ((benchPadTick % 240) < 12);
                    WriteVirtualPad(true, pressA ? XINPUT_A : (ushort)0, 0, 0, 0, 0, 0, 0);
                    return;
                }

                // Reference tour leaves driving/walking to the script's exact splines except gentle sprint
                if (scenario == "tour")
                {
                    if (benchPadScene == "Garage" || benchPadScene == "C4")
                        WriteVirtualPad(true, 0, 0, 0, 0, 22000, 0, 0);
                    else
                        WriteVirtualPad(true, 0, 0, 0, 0, 0, 0, 0);
                    return;
                }

                // Full Rush Hour / Stability virtual controller inputs (keep pad[0] connected every frame!)
                if (benchPadScene == "Garage")
                {
                    // Stay neutral while settling on ground so the player never runs frozen in place.
                    if (!benchPadGarageGo)
                    {
                        WriteVirtualPad(true, 0, 0, 0, 0, 0, 0, 0);
                        return;
                    }
                    // Gradual walk -> jog -> sprint ramp (no sudden teleport or instant full sprint).
                    benchPadGarageTick++;
                    bool sprint = benchPadGarageTick >= 540; // ~9s at 60Hz
                    short ly = benchPadGarageTick < 300 ? (short)14000 : (benchPadGarageTick < 540 ? (short)24000 : (short)32000);
                    ushort btn = sprint ? XINPUT_A : (ushort)0;
                    if (benchPadJumpTicks > 0)
                    {
                        benchPadJumpTicks--;
                        WriteVirtualPad(true, (ushort)(btn | XINPUT_X), 0, 0, 0, ly, 0, 0);
                    }
                    else if (benchPadSteerTicks > 0)
                    {
                        benchPadSteerTicks--;
                        WriteVirtualPad(true, btn, 0, 0, benchPadSteerX, (short)Math.Min((int)ly, 26000), 0, 0);
                    }
                    else
                    {
                        WriteVirtualPad(true, btn, 0, 0, 0, ly, 0, 0);
                    }
                }
                else if (benchPadScene == "Driving" || benchPadScene == "Escape")
                {
                    // Apply steady throttle (RT=205) so the vehicle never sits stopped with RT=0,
                    // while TASK::_TASK_VEHICLE_DRIVE_TO_COORD_2 steers along the spline.
                    WriteVirtualPad(true, 0, 0, 205, 0, 0, 0, 0);
                }
                else if (benchPadScene == "C4")
                {
                    // Walk straight forward cleanly; jump/steer around obstacles automatically when blocked.
                    if (benchPadJumpTicks > 0)
                    {
                        benchPadJumpTicks--;
                        WriteVirtualPad(true, XINPUT_X, 0, 0, 0, 24000, 0, 0);
                    }
                    else if (benchPadSteerTicks > 0)
                    {
                        benchPadSteerTicks--;
                        WriteVirtualPad(true, 0, 0, 0, benchPadSteerX, 22000, 0, 0);
                    }
                    else
                    {
                        WriteVirtualPad(true, 0, 0, 0, 0, 22000, 0, 0);
                    }
                }
                else if (benchPadScene == "Combat")
                {
                    // Exact WingVIn pursuit.rs rhythm + real gameplay-camera right-stick aim lock onto NPCs.
                    bool fire = (benchPadTick % 19) < 8;
                    WriteVirtualPad(true, 0, 255, fire ? (byte)255 : (byte)0, 0, 0, benchPadAimRx, benchPadAimRy);
                }
                else
                {
                    WriteVirtualPad(true, 0, 0, 0, 0, 0, 0, 0);
                }
            };
            benchPadTimer.Start();
        }

        void StopVirtualBenchPad()
        {
            if (benchPadTimer != null) { benchPadTimer.Stop(); benchPadTimer = null; }
            ReleaseVirtualPad();
        }
    }
}
