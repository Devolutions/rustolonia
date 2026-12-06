namespace Rustolonia.ParityScenes;

/// <summary>
/// Aligns the reference (.NET) and candidate (Rust) visual trees and reports
/// each difference once, at the visual where it starts: positions are compared
/// relative to the parent, so a moved panel does not flag its whole subtree.
/// </summary>
internal static class TreeDiff
{
    public static List<Finding> Compare(string scene, VisualNode reference, VisualNode candidate, double tolerance)
    {
        var findings = new List<Finding>();
        if (reference.Content is { } rc && candidate.Content is { } cc)
        {
            // The window chrome (template, layers) differs by design; compare
            // the window itself, then its content and everything below it.
            CompareNode(scene, reference, candidate, tolerance, findings, children: false);
            CompareNode(scene, rc, cc, tolerance, findings, children: true, local: false);
        }
        else
        {
            CompareNode(scene, reference, candidate, tolerance, findings, children: true);
        }
        return findings;
    }

    private static void CompareNode(string scene, VisualNode r, VisualNode c, double tolerance,
        List<Finding> findings, bool children = true, bool local = true)
    {
        var path = r.Path;
        var sizeDiffers = SizeDiffers(r, c, tolerance);
        var parentSizeDiffers = local && r.Parent is not null && c.Parent is not null && SizeDiffers(r.Parent, c.Parent, tolerance);
        // A visual that fills its parent on both cores only repeats the parent's finding.
        if (sizeDiffers && !(parentSizeDiffers && Fills(r, tolerance) && Fills(c, tolerance)))
            findings.Add(new Finding(scene, Category.Size, path,
                $"{r.Bounds.Width:0.##} x {r.Bounds.Height:0.##}", $"{c.Bounds.Width:0.##} x {c.Bounds.Height:0.##}"));
        // The content's parents differ (chrome), so its position is compared in the window.
        var (rb, cb, where) = local ? (r.Local, c.Local, "relative to the parent") : (r.Bounds, c.Bounds, "in the window");
        if (parentSizeDiffers)
            where += "; the parent's size differs, which may explain it";
        if (r.Parent is not null
            && (Differs(rb.X, cb.X, tolerance) || Differs(rb.Y, cb.Y, tolerance)))
            findings.Add(new Finding(scene, Category.Position, path,
                $"{rb.X:0.##}, {rb.Y:0.##}", $"{cb.X:0.##}, {cb.Y:0.##}", where));
        if (r.Visible != c.Visible)
            findings.Add(new Finding(scene, Category.Visibility, path, r.Visible.ToString(), c.Visible.ToString()));
        if (Math.Abs(r.Opacity - c.Opacity) > 0.01)
            findings.Add(new Finding(scene, Category.Opacity, path, $"{r.Opacity:0.##}", $"{c.Opacity:0.##}"));
        if (!r.Classes.SequenceEqual(c.Classes))
            findings.Add(new Finding(scene, Category.Classes, path, Join(r.Classes), Join(c.Classes)));
        // :pointerover and focus follow the mouse and the OS, not the core.
        var rp = r.Pseudo.Where(IsStatePseudo).ToList();
        var cp = c.Pseudo.Where(IsStatePseudo).ToList();
        if (!rp.SequenceEqual(cp))
            findings.Add(new Finding(scene, Category.Pseudo, path, Join(rp), Join(cp)));
        if (r.Text != c.Text)
            findings.Add(new Finding(scene, Category.Text, path, r.Text ?? "(none)", c.Text ?? "(none)"));

        if (!children)
            return;
        foreach (var (rc, cc) in Align(r.Children, c.Children))
        {
            if (rc is not null && cc is not null)
                CompareNode(scene, rc, cc, tolerance, findings);
            else if (rc is not null)
                findings.Add(new Finding(scene, Category.Missing, rc.Path, Describe(rc), "(none)",
                    $"{rc.Descendants().Count()} visual(s) in the subtree"));
            else if (cc is not null)
                findings.Add(new Finding(scene, Category.Extra, cc.Path, "(none)", Describe(cc),
                    $"{cc.Descendants().Count()} visual(s) in the subtree"));
        }
    }

    private static bool IsStatePseudo(string pseudo) =>
        pseudo is not (":pointerover" or ":focus" or ":focus-within" or ":focus-visible");

    private static bool Differs(double a, double b, double tolerance) => Math.Abs(a - b) > tolerance;

    private static bool SizeDiffers(VisualNode r, VisualNode c, double tolerance) =>
        Differs(r.Bounds.Width, c.Bounds.Width, tolerance) || Differs(r.Bounds.Height, c.Bounds.Height, tolerance);

    private static bool Fills(VisualNode node, double tolerance) =>
        node.Parent is { } p
        && !Differs(node.Bounds.X, p.Bounds.X, tolerance) && !Differs(node.Bounds.Y, p.Bounds.Y, tolerance)
        && !Differs(node.Bounds.Width, p.Bounds.Width, tolerance) && !Differs(node.Bounds.Height, p.Bounds.Height, tolerance);

    private static string Join(IEnumerable<string> values)
    {
        var text = string.Join(" ", values);
        return text.Length == 0 ? "(none)" : text;
    }

    private static string Describe(VisualNode node) =>
        node.Text is null ? $"{node.Key} {node.Bounds}" : $"{node.Key} {node.Bounds} \"{node.Text}\"";

    /// <summary>Pairs children by key with a longest common subsequence; the rest are unmatched.</summary>
    internal static List<(VisualNode? Reference, VisualNode? Candidate)> Align(
        IReadOnlyList<VisualNode> reference, IReadOnlyList<VisualNode> candidate)
    {
        var n = reference.Count;
        var m = candidate.Count;
        var lcs = new int[n + 1, m + 1];
        for (var i = n - 1; i >= 0; i--)
            for (var j = m - 1; j >= 0; j--)
                lcs[i, j] = reference[i].Key == candidate[j].Key
                    ? lcs[i + 1, j + 1] + 1
                    : Math.Max(lcs[i + 1, j], lcs[i, j + 1]);

        var pairs = new List<(VisualNode?, VisualNode?)>();
        int a = 0, b = 0;
        while (a < n && b < m)
        {
            if (reference[a].Key == candidate[b].Key)
                pairs.Add((reference[a++], candidate[b++]));
            else if (lcs[a + 1, b] >= lcs[a, b + 1])
                pairs.Add((reference[a++], null));
            else
                pairs.Add((null, candidate[b++]));
        }
        while (a < n)
            pairs.Add((reference[a++], null));
        while (b < m)
            pairs.Add((null, candidate[b++]));
        return pairs;
    }
}
