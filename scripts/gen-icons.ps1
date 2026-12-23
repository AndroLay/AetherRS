# AetherRS original multi-resolution icon generator (100% original programmatic GDI+ artwork).
# Generates 16..256 px PNG-encoded .ico files for all AetherRS apps and File Explorer, plus a visual QA contact sheet.
param(
    [string]$OutDir = (Join-Path $PSScriptRoot "..\assets\icons"),
    [string]$SheetPath = ""
)

$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null

Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.IO;

public static class AetherIconGen {
    static Color C(string hex, int a = 255) {
        int v = Convert.ToInt32(hex.TrimStart('#'), 16);
        return Color.FromArgb(a, (v >> 16) & 255, (v >> 8) & 255, v & 255);
    }

    static GraphicsPath RoundRect(float x, float y, float w, float h, float r) {
        var gp = new GraphicsPath();
        float d = Math.Min(r * 2f, Math.Min(w, h));
        if (d <= 0.1f) { gp.AddRectangle(new RectangleF(x, y, w, h)); return gp; }
        gp.AddArc(x, y, d, d, 180, 90);
        gp.AddArc(x + w - d, y, d, d, 270, 90);
        gp.AddArc(x + w - d, y + h - d, d, d, 0, 90);
        gp.AddArc(x, y + h - d, d, d, 90, 90);
        gp.CloseFigure();
        return gp;
    }

    static void FillRR(Graphics g, Brush b, float x, float y, float w, float h, float r) {
        using (var gp = RoundRect(x, y, w, h, r)) g.FillPath(b, gp);
    }

    static void DrawRR(Graphics g, Pen p, float x, float y, float w, float h, float r) {
        using (var gp = RoundRect(x, y, w, h, r)) g.DrawPath(p, gp);
    }

    static LinearGradientBrush Grad(float x0, float y0, float x1, float y1, string c0, string c1, int a0 = 255, int a1 = 255) {
        return new LinearGradientBrush(new PointF(x0, y0), new PointF(x1, y1), C(c0, a0), C(c1, a1));
    }

    static void DrawStar4(Graphics g, Brush b, float cx, float cy, float ro, float ri) {
        var pts = new PointF[8];
        for (int i = 0; i < 8; i++) {
            double ang = Math.PI / 4.0 * i - Math.PI / 2.0;
            float rad = (i % 2 == 0) ? ro : ri;
            pts[i] = new PointF(cx + (float)(rad * Math.Cos(ang)), cy + (float)(rad * Math.Sin(ang)));
        }
        g.FillPolygon(b, pts);
    }

    static Bitmap RenderIcon(int sz, Action<Graphics, bool> draw) {
        var bmp = new Bitmap(sz, sz, PixelFormat.Format32bppArgb);
        using (var g = Graphics.FromImage(bmp)) {
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.PixelOffsetMode = PixelOffsetMode.HighQuality;
            g.CompositingQuality = CompositingQuality.HighQuality;
            g.Clear(Color.Transparent);
            float k = sz / 256f;
            g.ScaleTransform(k, k);
            draw(g, sz <= 24);
        }
        return bmp;
    }

    static void SaveIco(string outPath, Action<Graphics, bool> draw) {
        int[] sizes = { 16, 24, 32, 48, 64, 256 };
        var frames = new List<Tuple<int, byte[]>>();
        foreach (int sz in sizes) {
            using (var bmp = RenderIcon(sz, draw))
            using (var ms = new MemoryStream()) {
                bmp.Save(ms, ImageFormat.Png);
                frames.Add(Tuple.Create(sz, ms.ToArray()));
            }
        }
        using (var fs = File.Create(outPath))
        using (var bw = new BinaryWriter(fs)) {
            bw.Write((ushort)0);
            bw.Write((ushort)1);
            bw.Write((ushort)frames.Count);
            int off = 6 + frames.Count * 16;
            foreach (var f in frames) {
                byte dim = (f.Item1 >= 256) ? (byte)0 : (byte)f.Item1;
                bw.Write(dim); bw.Write(dim);
                bw.Write((byte)0); bw.Write((byte)0);
                bw.Write((ushort)1); bw.Write((ushort)32);
                bw.Write((uint)f.Item2.Length);
                bw.Write((uint)off);
                off += f.Item2.Length;
            }
            foreach (var f in frames) bw.Write(f.Item2);
        }
    }

    // 1. File Explorer (aetherfiles.ico): warm amber glass folder + inner sheet + cyan accent bar
    static void DrawFiles(Graphics g, bool small) {
        using (var back = Grad(24, 36, 232, 224, "#F59E0B", "#B45309")) {
            var gp = new GraphicsPath();
            gp.AddArc(22, 40, 32, 32, 180, 90);
            gp.AddLine(38, 40, 96, 40);
            gp.AddLine(118, 66, 218, 66);
            gp.AddArc(202, 66, 32, 32, 270, 90);
            gp.AddArc(202, 186, 32, 32, 0, 90);
            gp.AddArc(22, 186, 32, 32, 90, 90);
            gp.CloseFigure();
            g.FillPath(back, gp);
            gp.Dispose();
        }
        using (var paper = Grad(44, 72, 212, 120, "#FFFFFF", "#FEF3C7")) {
            FillRR(g, paper, 42, 76, 172, 48, 10);
        }
        using (var front = Grad(22, 92, 234, 224, "#FCD34D", "#F59E0B")) {
            FillRR(g, front, 22, 92, 212, 128, 20);
        }
        using (var hi = new Pen(C("#FEF9C3", 170), small ? 8f : 4f)) {
            g.DrawLine(hi, 38, 96, 218, 96);
        }
        using (var acc = Grad(48, 182, 126, 202, "#38BDF8", "#2563EB")) {
            FillRR(g, acc, 44, 184, 78, 16, 8);
        }
    }

    // 2. Task Manager (aethertaskmgr.ico): dark telemetry tile + glowing cyan pulse waveform
    static void DrawTaskMgr(Graphics g, bool small) {
        using (var bg = Grad(20, 24, 236, 232, "#1E293B", "#0B1220")) {
            FillRR(g, bg, 20, 26, 216, 204, 30);
        }
        using (var rim = new Pen(C("#38BDF8", 110), small ? 8f : 4f)) {
            DrawRR(g, rim, 22, 28, 212, 200, 29);
        }
        if (!small) {
            using (var grid = new Pen(C("#94A3B8", 38), 2.5f)) {
                for (int x = 64; x <= 192; x += 42) g.DrawLine(grid, x, 46, x, 206);
                for (int y = 68; y <= 184; y += 38) g.DrawLine(grid, 38, y, 218, y);
            }
        }
        var pts = new PointF[] {
            new PointF(34, 152), new PointF(76, 152), new PointF(98, 122),
            new PointF(122, 182), new PointF(152, 74), new PointF(178, 146), new PointF(222, 146)
        };
        var area = new PointF[pts.Length + 2];
        Array.Copy(pts, area, pts.Length);
        area[pts.Length] = new PointF(222, 210);
        area[pts.Length + 1] = new PointF(34, 210);
        using (var fill = Grad(128, 70, 128, 214, "#22D3EE", "#0284C7", 115, 10)) {
            g.FillPolygon(fill, area);
        }
        using (var wave = new Pen(Grad(34, 128, 222, 128, "#38BDF8", "#67E8F9"), small ? 18f : 12f)) {
            wave.LineJoin = LineJoin.Round; wave.StartCap = LineCap.Round; wave.EndCap = LineCap.Round;
            g.DrawLines(wave, pts);
        }
        using (var dot = new SolidBrush(C("#E0F2FE"))) {
            g.FillEllipse(dot, 140, 62, 24, 24);
        }
    }

    // 3. Notepad (aethernotepad.ico): crisp sheet + teal-blue binder bar + clean lines
    static void DrawNotepad(Graphics g, bool small) {
        using (var sheet = Grad(36, 22, 220, 236, "#FFFFFF", "#DBEAFE")) {
            FillRR(g, sheet, 36, 26, 184, 206, 24);
        }
        using (var top = Grad(36, 26, 220, 82, "#0EA5E9", "#2563EB")) {
            FillRR(g, top, 36, 26, 184, 54, 20);
            g.FillRectangle(top, 36, 56, 184, 26);
        }
        if (!small) {
            using (var ring = new SolidBrush(C("#E0F2FE"))) {
                for (int i = 0; i < 4; i++) FillRR(g, ring, 62 + i * 38, 16, 14, 28, 7);
            }
        }
        using (var line = new SolidBrush(C("#64748B", 190))) {
            float lw = small ? 14f : 11f;
            FillRR(g, line, 62, 106, 132, lw, 5);
            FillRR(g, line, 62, 136, 114, lw, 5);
            FillRR(g, line, 62, 166, 126, lw, 5);
        }
        using (var acc = new SolidBrush(C("#0EA5E9"))) {
            FillRR(g, acc, 62, 194, 76, small ? 14f : 11f, 5);
        }
        using (var rim = new Pen(C("#93C5FD", 160), 3.5f)) {
            DrawRR(g, rim, 36, 26, 184, 206, 24);
        }
    }

    // 4. Calculator (aethercalc.ico): dark slate body + luminous display + blue = key
    static void DrawCalc(Graphics g, bool small) {
        using (var body = Grad(36, 18, 220, 238, "#334155", "#0F172A")) {
            FillRR(g, body, 36, 18, 184, 220, 28);
        }
        using (var scr = Grad(56, 38, 200, 92, "#E0F2FE", "#BAE6FD")) {
            FillRR(g, scr, 54, 38, 148, 52, 12);
        }
        using (var key = new SolidBrush(C("#94A3B8", 180))) {
            for (int r = 0; r < 3; r++) {
                for (int c = 0; c < 3; c++) {
                    if (c == 2 && r >= 1) continue;
                    FillRR(g, key, 54 + c * 52, 108 + r * 38, 42, 28, 8);
                }
            }
        }
        using (var eq = Grad(158, 146, 200, 212, "#38BDF8", "#2563EB")) {
            FillRR(g, eq, 158, 146, 44, 66, 10);
        }
        using (var rim = new Pen(C("#64748B", 140), 3.5f)) {
            DrawRR(g, rim, 36, 18, 184, 220, 28);
        }
    }

    // 5. Clock (aetherclock.ico): indigo-cyan gradient bezel + dark dial + 10:10 hands
    static void DrawClock(Graphics g, bool small) {
        using (var ring = Grad(20, 20, 236, 236, "#6366F1", "#06B6D4")) {
            g.FillEllipse(ring, 20, 20, 216, 216);
        }
        using (var face = Grad(38, 38, 218, 218, "#1E293B", "#0F172A")) {
            g.FillEllipse(face, 38, 38, 180, 180);
        }
        if (!small) {
            using (var tk = new Pen(C("#94A3B8", 150), 5f)) {
                tk.StartCap = LineCap.Round; tk.EndCap = LineCap.Round;
                for (int i = 0; i < 12; i++) {
                    double a = i * Math.PI / 6.0;
                    float r0 = (i % 3 == 0) ? 66f : 72f;
                    g.DrawLine(tk, 128 + (float)(r0 * Math.Cos(a)), 128 + (float)(r0 * Math.Sin(a)),
                                   128 + (float)(80f * Math.Cos(a)), 128 + (float)(80f * Math.Sin(a)));
                }
            }
        }
        using (var hr = new Pen(C("#F8FAFC"), small ? 18f : 13f)) {
            hr.StartCap = LineCap.Round; hr.EndCap = LineCap.Round;
            g.DrawLine(hr, 128, 128, 86, 102);
        }
        using (var mn = new Pen(C("#38BDF8"), small ? 14f : 10f)) {
            mn.StartCap = LineCap.Round; mn.EndCap = LineCap.Round;
            g.DrawLine(mn, 128, 128, 174, 88);
        }
        using (var cen = new SolidBrush(C("#F59E0B"))) {
            g.FillEllipse(cen, 114, 114, 28, 28);
        }
    }

    // 6. Snipping Tool (aethersnip.ico): dashed capture frame + violet/silver precision scissors
    static void DrawSnip(Graphics g, bool small) {
        using (var bg = Grad(24, 24, 232, 232, "#1E293B", "#0F172A")) {
            FillRR(g, bg, 24, 24, 208, 208, 28);
        }
        using (var dash = new Pen(C("#38BDF8"), small ? 12f : 8f)) {
            dash.DashStyle = DashStyle.Dash;
            DrawRR(g, dash, 44, 44, 168, 168, 16);
        }
        using (var blade = new Pen(C("#F8FAFC"), small ? 16f : 12f)) {
            blade.StartCap = LineCap.Round; blade.EndCap = LineCap.Round;
            g.DrawLine(blade, 88, 166, 186, 74);
            g.DrawLine(blade, 168, 166, 70, 74);
        }
        using (var ring = new Pen(C("#A78BFA"), small ? 14f : 11f)) {
            g.DrawEllipse(ring, 56, 152, 46, 46);
            g.DrawEllipse(ring, 154, 152, 46, 46);
        }
        using (var pin = new SolidBrush(C("#38BDF8"))) {
            g.FillEllipse(pin, 118, 112, 20, 20);
        }
    }

    // 7. Paint (aetherpaint.ico): smooth ivory artist palette + 5 colorful paint dots + angled brush
    static void DrawPaint(Graphics g, bool small) {
        using (var pal = Grad(22, 28, 234, 228, "#F8FAFC", "#CBD5E1")) {
            g.FillEllipse(pal, 20, 32, 212, 196);
        }
        using (var hole = new SolidBrush(C("#1E293B", 220))) {
            g.FillEllipse(hole, 152, 152, 42, 34);
        }
        string[] dots = { "#EF4444", "#F59E0B", "#10B981", "#3B82F6", "#8B5CF6" };
        float[,] pos = { {56, 128}, {68, 72}, {120, 52}, {172, 74}, {98, 170} };
        for (int i = 0; i < 5; i++) {
            using (var b = new SolidBrush(C(dots[i]))) {
                g.FillEllipse(b, pos[i, 0], pos[i, 1], 32, 32);
            }
        }
        using (var handle = new Pen(Grad(118, 150, 234, 34, "#0EA5E9", "#6366F1"), small ? 22f : 18f)) {
            handle.StartCap = LineCap.Round; handle.EndCap = LineCap.Round;
            g.DrawLine(handle, 122, 146, 224, 38);
        }
        using (var tip = new SolidBrush(C("#EC4899"))) {
            g.FillEllipse(tip, 96, 134, 36, 36);
        }
    }

    // 8. Camera (aethercam.ico): slate housing + blue glass lens + amber shutter accent
    static void DrawCam(Graphics g, bool small) {
        using (var top = Grad(80, 36, 176, 86, "#475569", "#334155")) {
            FillRR(g, top, 82, 40, 92, 42, 14);
        }
        using (var body = Grad(22, 66, 234, 218, "#334155", "#0F172A")) {
            FillRR(g, body, 22, 68, 212, 148, 28);
        }
        using (var sh = new SolidBrush(C("#F59E0B"))) {
            FillRR(g, sh, 176, 52, 34, 16, 8);
        }
        using (var outer = new SolidBrush(C("#94A3B8"))) {
            g.FillEllipse(outer, 70, 84, 116, 116);
        }
        using (var lens = Grad(82, 96, 174, 188, "#38BDF8", "#1D4ED8")) {
            g.FillEllipse(lens, 82, 96, 92, 92);
        }
        using (var core = new SolidBrush(C("#0F172A", 190))) {
            g.FillEllipse(core, 104, 118, 48, 48);
        }
        using (var glint = new SolidBrush(C("#E0F2FE", 220))) {
            g.FillEllipse(glint, 108, 112, 18, 18);
        }
    }

    // 8b. Sound Recorder (aetherrecorder.ico): red disc + white microphone
    static void DrawRecorder(Graphics g, bool small) {
        using (var disc = Grad(30, 20, 226, 236, "#F87171", "#B91C1C")) {
            g.FillEllipse(disc, 20, 20, 216, 216);
        }
        using (var white = new SolidBrush(C("#FFFFFF"))) {
            FillRR(g, white, 102, 58, 52, 88, 26);
            FillRR(g, white, small ? 118 : 121, 164, small ? 20 : 14, 28, 4);
            FillRR(g, white, 94, 188, 68, small ? 18 : 14, 7);
        }
        using (var arc = new Pen(C("#FFFFFF"), small ? 18f : 13f)) {
            arc.StartCap = LineCap.Round; arc.EndCap = LineCap.Round;
            g.DrawArc(arc, 80, 78, 96, 92, 0, 180);
        }
    }

    // 9. Fast File Search (aethersearch.ico): glowing cyan-blue glass magnifier + metallic handle
    static void DrawSearch(Graphics g, bool small) {
        using (var h = new Pen(Grad(154, 154, 230, 230, "#475569", "#1E293B"), small ? 34f : 26f)) {
            h.StartCap = LineCap.Round; h.EndCap = LineCap.Round;
            g.DrawLine(h, 156, 156, 222, 222);
        }
        using (var rim = Grad(24, 24, 184, 184, "#38BDF8", "#2563EB")) {
            g.FillEllipse(rim, 22, 22, 164, 164);
        }
        using (var glass = Grad(42, 42, 166, 166, "#E0F2FE", "#7DD3FC")) {
            g.FillEllipse(glass, 42, 42, 124, 124);
        }
        using (var arc = new Pen(C("#FFFFFF", 210), small ? 12f : 9f)) {
            arc.StartCap = LineCap.Round; arc.EndCap = LineCap.Round;
            g.DrawArc(arc, 58, 58, 92, 92, 200, 75);
        }
    }

    // 10. Photos (aetherphotos.ico): sunlit sky frame + layered emerald/teal mountains
    static void DrawPhotos(Graphics g, bool small) {
        using (var sky = Grad(22, 28, 234, 228, "#38BDF8", "#0284C7")) {
            FillRR(g, sky, 22, 30, 212, 196, 28);
        }
        using (var sun = new SolidBrush(C("#FDE047"))) {
            g.FillEllipse(sun, 156, 56, 44, 44);
        }
        using (var clip = RoundRect(22, 30, 212, 196, 28)) {
            g.SetClip(clip);
            using (var m1 = Grad(40, 110, 170, 226, "#34D399", "#059669")) {
                g.FillPolygon(m1, new PointF[] { new PointF(18, 230), new PointF(102, 112), new PointF(192, 230) });
            }
            using (var m2 = Grad(120, 130, 238, 226, "#14B8A6", "#0F766E")) {
                g.FillPolygon(m2, new PointF[] { new PointF(104, 230), new PointF(176, 134), new PointF(242, 230) });
            }
            g.ResetClip();
        }
        using (var rim = new Pen(C("#BAE6FD", 140), 4f)) {
            DrawRR(g, rim, 22, 30, 212, 196, 28);
        }
    }

    // 11. Media Player (aethermedia.ico): vibrant violet-magenta gradient disc + crisp white play glyph
    static void DrawMedia(Graphics g, bool small) {
        using (var bg = Grad(22, 22, 234, 234, "#EC4899", "#6366F1")) {
            FillRR(g, bg, 22, 22, 212, 212, 48);
        }
        using (var ring = new Pen(C("#FFFFFF", 80), small ? 8f : 5f)) {
            g.DrawEllipse(ring, 46, 46, 164, 164);
        }
        var tri = new PointF[] { new PointF(100, 78), new PointF(184, 128), new PointF(100, 178) };
        using (var play = new SolidBrush(C("#FFFFFF"))) {
            g.FillPolygon(play, tri);
        }
    }

    // 12. Volume Mixer (aethervolmixer.ico): blue acoustic speaker + cyan sound wave arcs
    static void DrawVolMixer(Graphics g, bool small) {
        using (var spk = Grad(24, 62, 146, 194, "#38BDF8", "#2563EB")) {
            var pts = new PointF[] {
                new PointF(30, 96), new PointF(76, 96), new PointF(134, 48),
                new PointF(134, 208), new PointF(76, 160), new PointF(30, 160)
            };
            g.FillPolygon(spk, pts);
        }
        using (var w1 = new Pen(C("#22D3EE"), small ? 20f : 15f)) {
            w1.StartCap = LineCap.Round; w1.EndCap = LineCap.Round;
            g.DrawArc(w1, 120, 76, 72, 104, -52, 104);
        }
        using (var w2 = new Pen(C("#67E8F9", 210), small ? 18f : 14f)) {
            w2.StartCap = LineCap.Round; w2.EndCap = LineCap.Round;
            g.DrawArc(w2, 146, 48, 86, 160, -56, 112);
        }
    }

    // 13. Disk Cleanup (aethercleanup.ico): metallic drive chassis + emerald sparkle wave
    static void DrawCleanup(Graphics g, bool small) {
        using (var drv = Grad(24, 88, 232, 224, "#64748B", "#1E293B")) {
            FillRR(g, drv, 24, 96, 208, 124, 24);
        }
        using (var bar = Grad(44, 174, 212, 198, "#34D399", "#06B6D4")) {
            FillRR(g, bar, 44, 174, 128, 22, 10);
        }
        using (var led = new SolidBrush(C("#38BDF8"))) {
            g.FillEllipse(led, 188, 174, 22, 22);
        }
        using (var star = Grad(80, 20, 180, 116, "#67E8F9", "#34D399")) {
            DrawStar4(g, star, 128, 72, 54, 15);
        }
        if (!small) {
            using (var s2 = new SolidBrush(C("#A7F3D0"))) {
                DrawStar4(g, s2, 194, 52, 22, 6);
            }
        }
    }

    // 14. Copy Progress Dialog (aethercopy.ico): dual overlapping sheets + emerald transfer badge
    static void DrawCopy(Graphics g, bool small) {
        using (var back = Grad(30, 22, 166, 178, "#60A5FA", "#2563EB")) {
            FillRR(g, back, 30, 24, 132, 156, 20);
        }
        using (var front = Grad(86, 62, 224, 228, "#FFFFFF", "#E2E8F0")) {
            FillRR(g, front, 86, 62, 136, 162, 20);
        }
        using (var rim = new Pen(C("#94A3B8", 160), 3.5f)) {
            DrawRR(g, rim, 86, 62, 136, 162, 20);
        }
        using (var ln = new SolidBrush(C("#94A3B8"))) {
            FillRR(g, ln, 108, 92, 92, 11, 5);
            FillRR(g, ln, 108, 118, 76, 11, 5);
        }
        using (var badge = Grad(110, 148, 212, 216, "#34D399", "#059669")) {
            FillRR(g, badge, 106, 152, 96, 50, 14);
        }
        using (var arr = new Pen(C("#FFFFFF"), small ? 14f : 10f)) {
            arr.StartCap = LineCap.Round; arr.EndCap = LineCap.Round; arr.LineJoin = LineJoin.Round;
            g.DrawLine(arr, 128, 177, 178, 177);
            g.DrawLines(arr, new PointF[] { new PointF(160, 162), new PointF(178, 177), new PointF(160, 192) });
        }
    }

    // 15. Admin Tools (aetheradmin.ico): cobalt faceted shield + crisp inner gear
    static void DrawAdmin(Graphics g, bool small) {
        var shield = new PointF[] {
            new PointF(128, 20), new PointF(216, 56), new PointF(206, 152),
            new PointF(128, 236), new PointF(50, 152), new PointF(40, 56)
        };
        using (var bg = Grad(40, 20, 216, 236, "#3B82F6", "#1E3A8A")) {
            g.FillPolygon(bg, shield);
        }
        using (var rim = new Pen(C("#93C5FD", 170), 4.5f)) {
            g.DrawPolygon(rim, shield);
        }
        using (var gear = new SolidBrush(C("#F8FAFC"))) {
            for (int i = 0; i < 8; i++) {
                double a = i * Math.PI / 4.0;
                float cx = 128 + (float)(42 * Math.Cos(a));
                float cy = 124 + (float)(42 * Math.Sin(a));
                g.FillEllipse(gear, cx - 12, cy - 12, 24, 24);
            }
            g.FillEllipse(gear, 90, 86, 76, 76);
        }
        using (var hole = new SolidBrush(C("#1D4ED8"))) {
            g.FillEllipse(hole, 108, 104, 40, 40);
        }
    }

    public static void GenerateAll(string outDir, string sheetPath) {
        var items = new List<Tuple<string, Action<Graphics, bool>>> {
            Tuple.Create("aetherfiles.ico",     (Action<Graphics, bool>)DrawFiles),
            Tuple.Create("aethertaskmgr.ico",  (Action<Graphics, bool>)DrawTaskMgr),
            Tuple.Create("aethernotepad.ico",  (Action<Graphics, bool>)DrawNotepad),
            Tuple.Create("aethercalc.ico",     (Action<Graphics, bool>)DrawCalc),
            Tuple.Create("aetherclock.ico",    (Action<Graphics, bool>)DrawClock),
            Tuple.Create("aethersnip.ico",     (Action<Graphics, bool>)DrawSnip),
            Tuple.Create("aetherpaint.ico",    (Action<Graphics, bool>)DrawPaint),
            Tuple.Create("aethercam.ico",      (Action<Graphics, bool>)DrawCam),
            Tuple.Create("aetherrecorder.ico", (Action<Graphics, bool>)DrawRecorder),
            Tuple.Create("aethersearch.ico",   (Action<Graphics, bool>)DrawSearch),
            Tuple.Create("aetherphotos.ico",   (Action<Graphics, bool>)DrawPhotos),
            Tuple.Create("aethermedia.ico",    (Action<Graphics, bool>)DrawMedia),
            Tuple.Create("aethervolmixer.ico", (Action<Graphics, bool>)DrawVolMixer),
            Tuple.Create("aethercleanup.ico",  (Action<Graphics, bool>)DrawCleanup),
            Tuple.Create("aethercopy.ico",     (Action<Graphics, bool>)DrawCopy),
            Tuple.Create("aetheradmin.ico",    (Action<Graphics, bool>)DrawAdmin),
        };
        foreach (var it in items) {
            SaveIco(Path.Combine(outDir, it.Item1), it.Item2);
        }

        if (!string.IsNullOrEmpty(sheetPath)) {
            int cols = 5, rows = 3, cell = 140;
            using (var sheet = new Bitmap(cols * cell, rows * cell, PixelFormat.Format32bppArgb))
            using (var g = Graphics.FromImage(sheet))
            using (var font = new Font("Segoe UI", 9.5f, FontStyle.Regular))
            using (var txt = new SolidBrush(C("#E2E8F0"))) {
                g.Clear(C("#18181B"));
                for (int i = 0; i < items.Count; i++) {
                    int cx = (i % cols) * cell;
                    int cy = (i / cols) * cell;
                    using (var icon96 = RenderIcon(96, items[i].Item2)) {
                        g.DrawImage(icon96, cx + 22, cy + 12, 96, 96);
                    }
                    string label = items[i].Item1.Replace(".ico", "");
                    g.DrawString(label, font, txt, new RectangleF(cx + 4, cy + 114, cell - 8, 22));
                }
                sheet.Save(sheetPath, ImageFormat.Png);
            }
        }
    }
}
"@

$logoIco = Join-Path $PSScriptRoot "..\assets\logo\aetherrs.ico"
if (Test-Path $logoIco) {
    Copy-Item $logoIco (Join-Path $OutDir "aethersetup.ico") -Force
}

[AetherIconGen]::GenerateAll($OutDir, $SheetPath)
Write-Host "Generated 16 original AetherRS icons in $OutDir"
