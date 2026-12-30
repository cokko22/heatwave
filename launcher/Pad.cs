// The launcher's controller support: how a pad drives the window, the way Steam Big Picture does.
//
// Kept pure (no WPF) so Tests.cs can check the mapping and the spatial focus choice without a
// window or a controller. Heatwave.cs turns the actions into focus moves and clicks.
//
// The model:
//   - the pad has two scopes: the sidebar (a vertical list of tabs) and the page beside it;
//   - up/down move to the nearest control that way (not WPF's tab order), so focus follows the
//     layout you see;
//   - left/right on a focused dropdown or switch changes its value (left = previous, right = next);
//   - otherwise right/accept from the sidebar enters the page, and back/left from the page returns
//     to the sidebar, which remembers which tab and which control you came from;
//   - LB/RB switch tabs, like the shoulder tabs in Big Picture.
using System;

namespace Heatwave
{
    /// <summary>What a tick of the pad asks for. A tick may ask for more than one.</summary>
    [Flags]
    public enum PadAction
    {
        None = 0,
        Up = 1,        // D-pad up, or the left stick tilted up
        Down = 2,      // D-pad down, or the left stick tilted down
        Left = 4,      // D-pad left, or the left stick tilted left
        Right = 8,     // D-pad right, or the left stick tilted right
        PrevTab = 64,  // LB: the sidebar tab above the one shown
        NextTab = 128, // RB: the sidebar tab below the one shown
        Accept = 256,  // A: enter the page from the sidebar, or open a dropdown, flip a switch, click a button
        Back = 512     // B: back to the sidebar, or to Home
    }

    /// <summary>The part of one XInput report the mapping reads.</summary>
    public struct PadInput
    {
        public ushort Pressed;   // XINPUT_GAMEPAD.wButtons, edge-triggered: held buttons are not in it
        public short ThumbX;     // sThumbLX
        public short ThumbY;     // sThumbLY
        public bool Repeating;   // the stick has been held long enough to repeat
    }

    public static class Pad
    {
        // XInput button bits (XINPUT_GAMEPAD_*).
        public const ushort DPadUp = 0x0001;
        public const ushort DPadDown = 0x0002;
        public const ushort DPadLeft = 0x0004;
        public const ushort DPadRight = 0x0008;
        public const ushort ButtonLB = 0x0100;
        public const ushort ButtonRB = 0x0200;
        public const ushort ButtonA = 0x1000;
        public const ushort ButtonB = 0x2000;

        /// <summary>How far the stick must tilt before a direction counts. The stick's range is
        /// -32768..32767, so this is about 37% of the way to the edge; the middle of its travel
        /// does nothing, so a worn stick does not scroll by itself.</summary>
        public const short StickDeadzone = 12000;

        /// <summary>How long a held stick waits before the next step, milliseconds.</summary>
        public const int RepeatMs = 180;

        /// <summary>What one tick asks for.</summary>
        public static PadAction Read(PadInput input)
        {
            PadAction action = PadAction.None;
            ushort pressed = input.Pressed;

            bool repeat = input.Repeating;
            bool up = (pressed & DPadUp) != 0 || (repeat && input.ThumbY > StickDeadzone);
            bool down = (pressed & DPadDown) != 0 || (repeat && input.ThumbY < -StickDeadzone);
            bool left = (pressed & DPadLeft) != 0 || (repeat && input.ThumbX < -StickDeadzone);
            bool right = (pressed & DPadRight) != 0 || (repeat && input.ThumbX > StickDeadzone);

            if (up) action |= PadAction.Up;
            if (down) action |= PadAction.Down;
            if (left) action |= PadAction.Left;
            if (right) action |= PadAction.Right;

            if ((pressed & ButtonLB) != 0) action |= PadAction.PrevTab;
            if ((pressed & ButtonRB) != 0) action |= PadAction.NextTab;
            if ((pressed & ButtonA) != 0) action |= PadAction.Accept;
            if ((pressed & ButtonB) != 0) action |= PadAction.Back;

            return action;
        }

        /// <summary>Whether the stick is tilted far enough to count as held. The caller keeps the
        /// repeat clock running while this is true and resets it when false.</summary>
        public static bool Holding(short thumbX, short thumbY)
        {
            return thumbX > StickDeadzone || thumbX < -StickDeadzone
                || thumbY > StickDeadzone || thumbY < -StickDeadzone;
        }

        /// <summary>The sidebar tab to show after a tab key, given the tab shown. Wraps.</summary>
        public static int NextTab(int current, bool forward, int count)
        {
            if (count <= 0) return 0;
            if (current < 0 || current >= count) current = 0;
            return (current + (forward ? 1 : count - 1)) % count;
        }

        /// <summary>The dropdown entry left after a left/right move. Wraps.</summary>
        public static int NextChoice(int current, bool forward, int count)
        {
            if (count <= 0) return -1;
            // Nothing picked yet: land on the first entry rather than stepping off the end.
            if (current < 0 || current >= count) return 0;
            return (current + (forward ? 1 : count - 1)) % count;
        }
    }

    /// <summary>A control's place on screen, in window coordinates.</summary>
    public struct Box
    {
        public double X, Y, W, H;

        public Box(double x, double y, double w, double h) { X = x; Y = y; W = w; H = h; }

        public double CX { get { return X + W / 2; } }
        public double CY { get { return Y + H / 2; } }
    }

    /// <summary>Which way the pad is pointing.</summary>
    public enum Way { Up, Down, Left, Right }

    /// <summary>
    /// Spatial focus: the control you would look at next in a direction.
    ///
    /// A candidate must lie that way (its centre past the current one's, on that axis) and is
    /// scored by how far it is that way plus a penalty for the distance off-axis, so a control
    /// straight above beats a closer one off to the side.
    /// </summary>
    public static class Spatial
    {
        /// <summary>Off-axis distance counts this much against a candidate. Above 1 so a straight
        /// neighbour wins over a diagonal one; below 2 so a near diagonal still beats a far one.</summary>
        public const double SidePenalty = 1.6;

        /// <summary>The index of the next control in `way`, or -1 when nothing lies that way.</summary>
        public static int Next(Box[] boxes, int from, Way way)
        {
            if (boxes == null || from < 0 || from >= boxes.Length) return -1;
            Box cur = boxes[from];
            int best = -1;
            double bestScore = double.MaxValue;
            for (int i = 0; i < boxes.Length; i++)
            {
                if (i == from) continue;
                Box c = boxes[i];
                double along, side;
                switch (way)
                {
                    case Way.Up: along = cur.CY - c.CY; side = Math.Abs(c.CX - cur.CX); break;
                    case Way.Down: along = c.CY - cur.CY; side = Math.Abs(c.CX - cur.CX); break;
                    case Way.Left: along = cur.CX - c.CX; side = Math.Abs(c.CY - cur.CY); break;
                    default: along = c.CX - cur.CX; side = Math.Abs(c.CY - cur.CY); break;
                }
                // Only controls whose centre lies beyond the current one's centre, that way: a
                // control directly above or beside (same centre) is not "in that direction".
                if (along <= 0.0) continue;
                double score = along + side * SidePenalty;
                if (score < bestScore)
                {
                    bestScore = score;
                    best = i;
                }
            }
            return best;
        }

        /// <summary>Where focus goes when the current control has nothing in that direction:
        /// the nearest control on that side of the whole list (wrapping), or -1.</summary>
        public static int Wrap(Box[] boxes, int from, Way way)
        {
            if (boxes == null || boxes.Length == 0) return -1;
            if (from < 0 || from >= boxes.Length) return 0;
            int best = -1;
            double bestScore = double.MaxValue;
            for (int i = 0; i < boxes.Length; i++)
            {
                if (i == from) continue;
                Box c = boxes[i];
                // Wrap to the far side: up wraps to the bottom, down to the top, left to the
                // rightmost, right to the leftmost.
                double score;
                switch (way)
                {
                    case Way.Up: score = -c.CY; break;
                    case Way.Down: score = c.CY; break;
                    case Way.Left: score = -c.CX; break;
                    default: score = c.CX; break;
                }
                if (score < bestScore) { bestScore = score; best = i; }
            }
            return best;
        }
    }
}
