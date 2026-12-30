// Plain checks for Pad / Spatial (no WPF, no controller).
using System;
using Heatwave;

static class NavTests
{
    static int failed;

    static void Check(string name, bool ok)
    {
        Console.WriteLine((ok ? "  ok   " : "  FAIL ") + name);
        if (!ok) failed++;
    }

    static void Main()
    {
        // The layout a Big Picture menu has: a sidebar column on the left, page rows on the right.
        // index 0,1,2 = sidebar tabs (100,100),(100,160),(100,220)
        // index 3 = page row A (320,120), 4 = page row B (320,180), 5 = page row B's button (600,180)
        var boxes = new[]
        {
            new Box(10, 100, 180, 40),
            new Box(10, 150, 180, 40),
            new Box(10, 200, 180, 40),
            new Box(300, 100, 220, 40),
            new Box(300, 160, 220, 40),
            new Box(560, 160, 140, 40),
        };

        int down1 = Spatial.Next(boxes, 0, Way.Down);
        Check("sidebar down goes to the next tab", down1 == 1);
        int up0 = Spatial.Next(boxes, 1, Way.Up);
        Check("sidebar up goes back to the first tab", up0 == 0);

        int rightFromSidebar = Spatial.Next(boxes, 0, Way.Right);
        Check("sidebar right enters the page at the nearest row (A)", rightFromSidebar == 3);

        int rightOnRow = Spatial.Next(boxes, 4, Way.Right);
        Check("right on a row reaches the button beside it", rightOnRow == 5);

        int leftToSidebar = Spatial.Next(boxes, 3, Way.Left);
        Check("left from the page returns to the sidebar", leftToSidebar == 0);

        int downPage = Spatial.Next(boxes, 3, Way.Down);
        Check("down on the page goes to the row below", downPage == 4);

        int none = Spatial.Next(new[] { boxes[0] }, 0, Way.Right);
        Check("no control that way gives -1", none == -1);

        // A control directly above must beat a closer diagonal one.
        var layout = new[]
        {
            new Box(100, 200, 80, 40),   // cur
            new Box(100, 100, 80, 40),   // straight above, 100 up
            new Box(160, 120, 80, 40),   // diagonal: 80 up, 60 across
        };
        int straight = Spatial.Next(layout, 0, Way.Up);
        Check("straight neighbour beats the nearer diagonal", straight == 1);

        // Wrap: from the bottom row down goes to the top.
        int wrapped = Spatial.Wrap(boxes, 4, Way.Down);
        Check("wrap at the bottom returns to the top", wrapped == 0);

        // Padding mapping still sane.
        Check("A maps to Accept", Pad.Read(new PadInput { Pressed = Pad.ButtonA }) == PadAction.Accept);
        Check("stick inside deadzone does nothing", Pad.Read(new PadInput { ThumbX = 9000, ThumbY = 9000, Repeating = true }) == PadAction.None);
        Check("stick right gives Right", (Pad.Read(new PadInput { ThumbX = 20000, Repeating = true }) & PadAction.Right) != 0);
        Check("next tab wraps", Pad.NextTab(6, true, 7) == 0);
        Check("choice cycles", Pad.NextChoice(2, true, 3) == 0);

        Console.WriteLine();
        Console.WriteLine(failed == 0 ? "ALL PASS" : failed + " FAILED");
        Environment.Exit(failed == 0 ? 0 : 1);
    }
}
