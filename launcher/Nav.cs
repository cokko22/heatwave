// The launcher's controller support: the WPF half.
//
// Pad.cs holds the pure mapping and the spatial-focus maths (so Tests.cs checks them without a
// window). This file finds the controls that can take focus on the page, measures their places
// on screen, and applies one tick of the pad. Big Picture style:
//   - the sidebar (the Nav list) and the page are two scopes; focus moves between them the way
//     the layout looks, not by WPF's tab order;
//   - each tab remembers which control was focused when you left it;
//   - on a ComboBox or a RadioButton group, left/right changes the value;
//   - LB/RB switch tabs; B goes back to the sidebar, then to Home.
using System;
using System.Collections.Generic;
using System.Linq;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;

namespace Heatwave
{
    sealed partial class Launcher
    {
        // ---- XInput ----
        [DllImport("xinput1_4.dll", EntryPoint = "XInputGetState")]
        static extern int XInputGetState14(int dwUserIndex, out XINPUT_STATE pState);

        [DllImport("xinput9_1_0.dll", EntryPoint = "XInputGetState")]
        static extern int XInputGetState910(int dwUserIndex, out XINPUT_STATE pState);

        static bool ReadPad(out XINPUT_STATE state)
        {
            for (int i = 0; i < 4; i++)
            {
                try { if (XInputGetState14(i, out state) == 0) return true; }
                catch (DllNotFoundException)
                {
                    try { if (XInputGetState910(i, out state) == 0) return true; }
                    catch { break; }
                }
                catch { }
            }
            // Fallback: SDL3 gamepad support (DualSense, DualShock 4, Switch Pro, etc.) when SDL3.dll is present beside Heatwave.exe.
            if (ReadSdlPad(out state)) return true;
            state = default(XINPUT_STATE);
            return false;
        }

        // ---- SDL3 (optional, for DualSense / DualShock 4 / Switch Pro) ----
        const uint SDL_INIT_GAMEPAD = 0x00002000;
        const int SDL_GAMEPAD_BUTTON_SOUTH = 0;
        const int SDL_GAMEPAD_BUTTON_EAST = 1;
        const int SDL_GAMEPAD_BUTTON_LEFT_SHOULDER = 9;
        const int SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER = 10;
        const int SDL_GAMEPAD_BUTTON_DPAD_UP = 11;
        const int SDL_GAMEPAD_BUTTON_DPAD_DOWN = 12;
        const int SDL_GAMEPAD_BUTTON_DPAD_LEFT = 13;
        const int SDL_GAMEPAD_BUTTON_DPAD_RIGHT = 14;
        const int SDL_GAMEPAD_AXIS_LEFTX = 0;
        const int SDL_GAMEPAD_AXIS_LEFTY = 1;

        [DllImport("SDL3.dll", CallingConvention = CallingConvention.Cdecl)]
        static extern byte SDL_Init(uint flags);
        [DllImport("SDL3.dll", CallingConvention = CallingConvention.Cdecl)]
        static extern void SDL_UpdateGamepads();
        [DllImport("SDL3.dll", CallingConvention = CallingConvention.Cdecl)]
        static extern IntPtr SDL_GetGamepads(out int count);
        [DllImport("SDL3.dll", CallingConvention = CallingConvention.Cdecl)]
        static extern void SDL_free(IntPtr mem);
        [DllImport("SDL3.dll", CallingConvention = CallingConvention.Cdecl)]
        static extern IntPtr SDL_OpenGamepad(uint instanceId);
        [DllImport("SDL3.dll", CallingConvention = CallingConvention.Cdecl)]
        static extern byte SDL_GetGamepadButton(IntPtr gamepad, int button);
        [DllImport("SDL3.dll", CallingConvention = CallingConvention.Cdecl)]
        static extern short SDL_GetGamepadAxis(IntPtr gamepad, int axis);

        static bool sdlTried, sdlReady;
        static IntPtr sdlPad = IntPtr.Zero;

        static bool ReadSdlPad(out XINPUT_STATE state)
        {
            state = default(XINPUT_STATE);
            try
            {
                if (!sdlTried)
                {
                    sdlTried = true;
                    sdlReady = SDL_Init(SDL_INIT_GAMEPAD) != 0;
                }
                if (!sdlReady) return false;
                SDL_UpdateGamepads();
                if (sdlPad == IntPtr.Zero)
                {
                    int count;
                    IntPtr ids = SDL_GetGamepads(out count);
                    if (ids != IntPtr.Zero)
                    {
                        try
                        {
                            if (count > 0)
                            {
                                uint first = (uint)Marshal.ReadInt32(ids, 0);
                                sdlPad = SDL_OpenGamepad(first);
                            }
                        }
                        finally { SDL_free(ids); }
                    }
                }
                if (sdlPad == IntPtr.Zero) return false;
                ushort b = 0;
                if (SDL_GetGamepadButton(sdlPad, SDL_GAMEPAD_BUTTON_DPAD_UP) != 0) b |= Pad.DPadUp;
                if (SDL_GetGamepadButton(sdlPad, SDL_GAMEPAD_BUTTON_DPAD_DOWN) != 0) b |= Pad.DPadDown;
                if (SDL_GetGamepadButton(sdlPad, SDL_GAMEPAD_BUTTON_DPAD_LEFT) != 0) b |= Pad.DPadLeft;
                if (SDL_GetGamepadButton(sdlPad, SDL_GAMEPAD_BUTTON_DPAD_RIGHT) != 0) b |= Pad.DPadRight;
                if (SDL_GetGamepadButton(sdlPad, SDL_GAMEPAD_BUTTON_LEFT_SHOULDER) != 0) b |= Pad.ButtonLB;
                if (SDL_GetGamepadButton(sdlPad, SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER) != 0) b |= Pad.ButtonRB;
                if (SDL_GetGamepadButton(sdlPad, SDL_GAMEPAD_BUTTON_SOUTH) != 0) b |= Pad.ButtonA;
                if (SDL_GetGamepadButton(sdlPad, SDL_GAMEPAD_BUTTON_EAST) != 0) b |= Pad.ButtonB;
                state.Gamepad.wButtons = b;
                state.Gamepad.sThumbLX = SDL_GetGamepadAxis(sdlPad, SDL_GAMEPAD_AXIS_LEFTX);
                // SDL Y-axis is down-positive; XInput is up-positive.
                int ly = -SDL_GetGamepadAxis(sdlPad, SDL_GAMEPAD_AXIS_LEFTY);
                state.Gamepad.sThumbLY = (short)(ly > 32767 ? 32767 : ly);
                return true;
            }
            catch
            {
                sdlReady = false;
                return false;
            }
        }

        [StructLayout(LayoutKind.Sequential)]
        struct XINPUT_STATE { public uint dwPacketNumber; public XINPUT_GAMEPAD Gamepad; }

        [StructLayout(LayoutKind.Sequential)]
        struct XINPUT_GAMEPAD
        {
            public ushort wButtons;
            public byte bLeftTrigger, bRightTrigger;
            public short sThumbLX, sThumbLY, sThumbRX, sThumbRY;
        }

        ushort lastPadButtons;
        DateTime lastPadMove = DateTime.MinValue;
        DispatcherTimer padTimer;

        /// <summary>Which page was showing when the pad last ran, and the control focus was on
        /// when the sidebar was left for that page (so returning remembers it).</summary>
        string padPage;
        UIElement padSidebarAt;

        void StartController()
        {
            padTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(50) };
            padTimer.Tick += delegate { PadTick(); };
            padTimer.Start();
        }

        /// <summary>One poll of the pad.</summary>
        void PadTick()
        {
            XINPUT_STATE st;
            if (!Window.IsActive || !ReadPad(out st))
            {
                lastPadButtons = 0;
                lastPadMove = DateTime.MinValue;
                return;
            }

            ushort buttons = st.Gamepad.wButtons;
            ushort pressed = (ushort)(buttons & ~lastPadButtons);
            lastPadButtons = buttons;

            bool holding = Pad.Holding(st.Gamepad.sThumbLX, st.Gamepad.sThumbLY);
            DateTime now = DateTime.UtcNow;
            bool repeat = holding && (now - lastPadMove).TotalMilliseconds > Pad.RepeatMs;
            if (!holding) lastPadMove = DateTime.MinValue;
            else if (repeat) lastPadMove = now;

            var action = Pad.Read(new PadInput
            {
                Pressed = pressed,
                ThumbX = st.Gamepad.sThumbLX,
                ThumbY = st.Gamepad.sThumbLY,
                Repeating = repeat,
            });
            if (action == PadAction.None) return;

            // When a dialog is open the pad drives the dialog only.
            if (Find<Grid>("Ask").Visibility == Visibility.Visible)
            {
                if ((action & PadAction.Back) != 0) { Asked(); return; }
                if ((action & (PadAction.Left | PadAction.Right)) != 0)
                    MoveInDialog((action & PadAction.Right) != 0);
                if ((action & PadAction.Accept) != 0) PressFocused();
                return;
            }

            if ((action & (PadAction.PrevTab | PadAction.NextTab)) != 0)
            {
                var nav = NavItems();
                int cur = Math.Max(0, nav.IndexOf(NavItems().FirstOrDefault(n => n.IsChecked == true)));
                int next = Pad.NextTab(cur, (action & PadAction.NextTab) != 0, nav.Count);
                nav[next].IsChecked = true;
                // The tab switch re-makes the page; put focus on the sidebar item so the next
                // direction moves from a known place.
                nav[next].Focus();
                padPage = null;
                return;
            }

            if ((action & PadAction.Accept) != 0)
            {
                if (PadOnSidebar()) EnterPage();
                else PressFocused();
                return;
            }

            if ((action & PadAction.Back) != 0)
            {
                if (PadOnSidebar())
                {
                    var home = NavItems().FirstOrDefault(n => (string)n.Content == "Home");
                    if (home != null && home.IsChecked != true) home.IsChecked = true;
                    if (home != null) home.Focus();
                }
                else
                {
                    LeaveToSidebar();
                }
                return;
            }

            bool horizontal = (action & (PadAction.Left | PadAction.Right)) != 0;
            bool vertical = (action & (PadAction.Up | PadAction.Down)) != 0;

            if (horizontal)
            {
                Way way = (action & PadAction.Right) != 0 ? Way.Right : Way.Left;
                if (TryChangeValue(way)) return;
            }

            Way dir;
            if ((action & PadAction.Up) != 0) dir = Way.Up;
            else if ((action & PadAction.Down) != 0) dir = Way.Down;
            else if ((action & PadAction.Left) != 0) dir = Way.Left;
            else if ((action & PadAction.Right) != 0) dir = Way.Right;
            else return;

            MoveFocus(dir);
        }

        List<RadioButton> NavItems()
        {
            return Find<StackPanel>("Nav").Children.OfType<RadioButton>().ToList();
        }

        bool PadOnSidebar()
        {
            var focused = Keyboard.FocusedElement as DependencyObject;
            return focused != null && NavItems().Any(n => ReferenceEquals(n, focused) || IsInside(focused, n));
        }

        /// <summary>The controls the pad can land on: visible, enabled, focusable, and inside the
        /// page showing (or the sidebar).</summary>
        List<Control> PadTargets()
        {
            var root = tab == "Home" ? (FrameworkElement)Find<Grid>("Home") : Find<ScrollViewer>("Sheet");
            var list = new List<Control>();
            foreach (var c in All<Control>(root))
            {
                if (!c.IsVisible || !IsEnabled(c) || !c.Focusable) continue;
                // Buttons styled as window chrome are not focusable anyway; skip plain textboxes.
                if (c is TextBox && !(c is ComboBox)) continue;
                if (c is ScrollBar) continue;
                list.Add(c);
            }
            return list;
        }

        static IEnumerable<T> All<T>(DependencyObject root) where T : DependencyObject
        {
            if (root is Visual || root is System.Windows.Media.Media3D.Visual3D)
            {
                var n = VisualTreeHelper.GetChildrenCount(root);
                for (int i = 0; i < n; i++)
                {
                    var child = VisualTreeHelper.GetChild(root, i);
                    var t = child as T;
                    if (t != null) yield return t;
                    foreach (var g in All<T>(child)) yield return g;
                }
            }
        }

        static bool IsEnabled(Control c)
        {
            DependencyObject d = c;
            while (d != null)
            {
                var ui = d as UIElement;
                if (ui != null && !ui.IsEnabled) return false;
                d = VisualTreeHelper.GetParent(d);
            }
            return true;
        }

        static bool IsInside(DependencyObject child, DependencyObject anc)
        {
            DependencyObject d = child;
            while (d != null)
            {
                if (ReferenceEquals(d, anc)) return true;
                d = VisualTreeHelper.GetParent(d);
            }
            return false;
        }

        /// <summary>A control's rectangle in window coordinates.</summary>
        Box PadBox(Control c)
        {
            try
            {
                var p = c.TranslatePoint(new Point(0, 0), Window);
                return new Box(p.X, p.Y, c.ActualWidth, c.ActualHeight);
            }
            catch (InvalidOperationException)
            {
                return new Box(0, 0, 0, 0);
            }
        }

        /// <summary>Where the controls are on screen, in the same order as `targets`.</summary>
        Box[] PadBoxes(List<Control> targets)
        {
            var boxes = new Box[targets.Count];
            for (int i = 0; i < targets.Count; i++) boxes[i] = PadBox(targets[i]);
            return boxes;
        }

        void MoveFocus(Way dir)
        {
            var targets = NavItems().Count > 0 && PadOnSidebar() ? null : PadTargets();
            if (PadOnSidebar())
            {
                var nav = NavItems();
                var boxes = PadBoxes(nav.Cast<Control>().ToList());
                int at = nav.FindIndex(n => ReferenceEquals(n, Keyboard.FocusedElement) || IsInside(Keyboard.FocusedElement as DependencyObject ?? n, n));
                if (at < 0) { nav[0].Focus(); return; }

                if (dir == Way.Up || dir == Way.Down)
                {
                    int next = Spatial.Next(boxes, at, dir);
                    if (next < 0) next = Spatial.Wrap(boxes, at, dir);
                    if (next >= 0) FocusControl(nav[next]);
                    return;
                }

                // Left/right from the sidebar: into the page, or onto the sidebar's own buttons
                // (the Fluxer/Ko-fi links sit below the list).
                if (dir == Way.Right)
                {
                    EnterPage();
                    return;
                }
                // Left has nowhere on the sidebar except the controls left of it: move within
                // the sidebar's own focusables (links below) if any.
                MoveWithinNavEdge(dir);
                return;
            }

            if (targets == null || targets.Count == 0)
            {
                LeaveToSidebar();
                return;
            }

            var allBoxes = PadBoxes(targets);
            int cur = targets.FindIndex(t => ReferenceEquals(t, Keyboard.FocusedElement) || IsInside(Keyboard.FocusedElement as DependencyObject ?? t, t));
            if (cur < 0)
            {
                targets[0].Focus();
                return;
            }

            int nxt = Spatial.Next(allBoxes, cur, dir);
            if (nxt >= 0) { FocusControl(targets[nxt]); return; }

            // Nothing that way inside the page: go sideways into the sidebar (left), or wrap.
            if (dir == Way.Left)
            {
                LeaveToSidebar();
                return;
            }
            if (dir == Way.Right)
            {
                // rightmost control: stay
                return;
            }
            int wrap = Spatial.Wrap(allBoxes, cur, dir);
            if (wrap >= 0) FocusControl(targets[wrap]);
        }

        void MoveWithinNavEdge(Way dir)
        {
            // Left of the sidebar list: the two link buttons are below the list, not to the left;
            // treat left as no-op so focus stays on the sidebar.
        }

        void FocusControl(Control c)
        {
            c.Focus();
            // Bring a control in the scrollable sheet into view.
            var fe = c as FrameworkElement;
            if (fe != null && tab != "Home") fe.BringIntoView();
        }

        /// <summary>From the sidebar into the page: focus the page's first control, or the one
        /// remembered for this tab.</summary>
        void EnterPage()
        {
            var targets = PadTargets();
            if (targets.Count == 0)
            {
                // A page with nothing focusable: stay on the sidebar.
                return;
            }
            UIElement remember = null;
            if (padPage == tab && padSidebarAt != null) remember = padSidebarAt;
            var pick = targets.FirstOrDefault(t => ReferenceEquals(t, remember)) ?? targets[0];
            FocusControl(pick);
            padPage = tab;
        }

        /// <summary>Back to the sidebar, on the tab that is shown.</summary>
        void LeaveToSidebar()
        {
            // Remember where we were in the page so the next Entry returns there.
            var focused = Keyboard.FocusedElement as UIElement;
            if (focused != null) padSidebarAt = focused;
            padPage = tab;
            var nav = NavItems();
            var cur = nav.FirstOrDefault(n => n.IsChecked == true);
            (cur ?? nav[0]).Focus();
        }

        /// <summary>Left/right on a ComboBox or a RadioButton group changes the value.</summary>
        bool TryChangeValue(Way way)
        {
            bool forward = way == Way.Right;
            var focused = Keyboard.FocusedElement;

            var cb = focused as ComboBox;
            if (cb != null && cb.Items.Count > 0)
            {
                int next = Pad.NextChoice(cb.SelectedIndex, forward, cb.Items.Count);
                if (next >= 0) cb.SelectedIndex = next;
                return true;
            }

            var rb = focused as RadioButton;
            if (rb != null)
            {
                // A radio group (e.g. the graphics profile cards) behaves like a segmented control.
                var group = PadTargets().OfType<RadioButton>()
                    .Where(r => r.GroupName == rb.GroupName && !string.IsNullOrEmpty(r.GroupName))
                    .OrderBy(r => PadBox(r).X).ToList();
                if (group.Count > 1)
                {
                    int at = group.IndexOf(rb);
                    int next = Pad.NextChoice(at, forward, group.Count);
                    if (next >= 0 && next != at)
                    {
                        group[next].IsChecked = true;
                        group[next].Focus();
                    }
                    return true;
                }
            }
            return false;
        }

        void PressFocused()
        {
            var focused = Keyboard.FocusedElement as UIElement;
            if (focused == null) return;
            var cb = focused as ComboBox;
            if (cb != null) { cb.IsDropDownOpen = !cb.IsDropDownOpen; return; }
            var toggle = focused as ToggleButton;
            if (toggle != null) { toggle.IsChecked = !(toggle.IsChecked ?? false); return; }
            var radio = focused as RadioButton;
            if (radio != null) { radio.IsChecked = true; return; }
            var button = focused as ButtonBase;
            if (button != null) { button.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent)); return; }
        }

        void MoveInDialog(bool right)
        {
            FocusControl(right ? Find<Button>("AskYes") : Find<Button>("AskNo"));
        }
    }
}
