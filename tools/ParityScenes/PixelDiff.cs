namespace Rustolonia.ParityScenes;

internal sealed record PixelOptions(int Threshold, int MinPixels, int MaxCrops);

internal sealed record PixelResult(int Compared, int Differing, List<Finding> Findings);

/// <summary>
/// Compares the two window captures pixel by pixel and charges each differing
/// pixel to the deepest visual of the reference tree that covers it, so the
/// report names the control that renders differently rather than a rectangle.
/// </summary>
internal static class PixelDiff
{
    public static PixelResult Compare(
        string scene, Rgba reference, Rgba candidate, VisualNode referenceTree,
        PixelOptions options, string outDir)
    {
        var findings = new List<Finding>();
        if (reference.Width != candidate.Width || reference.Height != candidate.Height)
            findings.Add(new Finding(scene, Category.ImageSize, referenceTree.Path,
                $"{reference.Width} x {reference.Height}", $"{candidate.Width} x {candidate.Height}",
                "only the overlapping area is compared"));

        var width = Math.Min(reference.Width, candidate.Width);
        var height = Math.Min(reference.Height, candidate.Height);
        var mask = new bool[width * height];
        var counts = new Dictionary<VisualNode, int>();
        var differing = 0;
        for (var y = 0; y < height; y++)
            for (var x = 0; x < width; x++)
            {
                if (Distance(reference, candidate, x, y) <= options.Threshold)
                    continue;
                mask[y * width + x] = true;
                differing++;
                var node = referenceTree.HitTest(x, y) ?? referenceTree;
                counts[node] = counts.GetValueOrDefault(node) + 1;
            }

        Directory.CreateDirectory(outDir);
        Png.Write(Path.Combine(outDir, $"{scene}.diff.png"), Composite(reference, candidate, mask, width, height));

        var crops = 0;
        foreach (var (node, count) in counts.OrderByDescending(p => p.Value).ThenBy(p => p.Key.Path, StringComparer.Ordinal))
        {
            if (count < options.MinPixels)
                continue;
            string? image = null;
            if (crops < options.MaxCrops)
            {
                image = $"{scene}.crop{crops++}.png";
                Png.Write(Path.Combine(outDir, image), Crop(reference, candidate, mask, width, height, node.Bounds));
            }
            var area = Math.Max(1, (int)Math.Round(node.Bounds.Width * node.Bounds.Height));
            findings.Add(new Finding(scene, Category.Pixels, node.Path,
                node.Bounds.ToString(), $"{count} px differ",
                $"{100.0 * count / area:0.#}% of the visual's area")
            {
                Image = image,
                Weight = count,
            });
        }
        return new PixelResult(width * height, differing, findings);
    }

    /// <summary>Largest channel difference after compositing both pixels over white.</summary>
    private static int Distance(Rgba a, Rgba b, int x, int y)
    {
        var oa = a.Offset(x, y);
        var ob = b.Offset(x, y);
        var max = 0;
        for (var c = 0; c < 3; c++)
            max = Math.Max(max, Math.Abs(OverWhite(a.Pixels[oa + c], a.Pixels[oa + 3]) - OverWhite(b.Pixels[ob + c], b.Pixels[ob + 3])));
        return max;
    }

    private static int OverWhite(byte value, byte alpha) => (value * alpha + 255 * (255 - alpha) + 127) / 255;

    private const int Gap = 8;

    /// <summary>Reference | candidate | the reference faded, with differing pixels in red.</summary>
    private static Rgba Composite(Rgba reference, Rgba candidate, bool[] mask, int width, int height)
    {
        var h = Math.Max(reference.Height, candidate.Height);
        var image = new Rgba(reference.Width + candidate.Width + width + 2 * Gap, h);
        Fill(image, 128);
        Blit(reference, image, 0, 0, 0, 0, reference.Width, reference.Height);
        Blit(candidate, image, reference.Width + Gap, 0, 0, 0, candidate.Width, candidate.Height);
        Heat(reference, mask, width, image, reference.Width + candidate.Width + 2 * Gap, 0, 0, 0, width, height);
        return image;
    }

    /// <summary>The same three panels around one visual, scaled up so small controls stay legible.</summary>
    private static Rgba Crop(Rgba reference, Rgba candidate, bool[] mask, int width, int height, Box bounds)
    {
        const int pad = 6;
        var x0 = Math.Clamp((int)Math.Floor(bounds.X) - pad, 0, width - 1);
        var y0 = Math.Clamp((int)Math.Floor(bounds.Y) - pad, 0, height - 1);
        var x1 = Math.Clamp((int)Math.Ceiling(bounds.Right) + pad, x0 + 1, width);
        var y1 = Math.Clamp((int)Math.Ceiling(bounds.Bottom) + pad, y0 + 1, height);
        int w = x1 - x0, h = y1 - y0;
        var panels = new Rgba(3 * w + 2 * Gap, h);
        Fill(panels, 128);
        Blit(reference, panels, 0, 0, x0, y0, w, h);
        Blit(candidate, panels, w + Gap, 0, x0, y0, w, h);
        Heat(reference, mask, width, panels, 2 * (w + Gap), 0, x0, y0, w, h);
        var scale = Math.Clamp(480 / Math.Max(w, h), 1, 4);
        return Scale(panels, scale);
    }

    private static void Fill(Rgba image, byte gray)
    {
        for (var i = 0; i < image.Pixels.Length; i += 4)
        {
            image.Pixels[i] = image.Pixels[i + 1] = image.Pixels[i + 2] = gray;
            image.Pixels[i + 3] = 255;
        }
    }

    private static void Blit(Rgba source, Rgba target, int tx, int ty, int sx, int sy, int w, int h)
    {
        for (var y = 0; y < h && sy + y < source.Height; y++)
            for (var x = 0; x < w && sx + x < source.Width; x++)
            {
                var s = source.Offset(sx + x, sy + y);
                var t = target.Offset(tx + x, ty + y);
                for (var c = 0; c < 3; c++)
                    target.Pixels[t + c] = (byte)OverWhite(source.Pixels[s + c], source.Pixels[s + 3]);
                target.Pixels[t + 3] = 255;
            }
    }

    private static void Heat(Rgba reference, bool[] mask, int maskWidth, Rgba target, int tx, int ty, int sx, int sy, int w, int h)
    {
        for (var y = 0; y < h; y++)
            for (var x = 0; x < w; x++)
            {
                var t = target.Offset(tx + x, ty + y);
                if (mask[(sy + y) * maskWidth + sx + x])
                {
                    target.Pixels[t] = 255;
                    target.Pixels[t + 1] = 0;
                    target.Pixels[t + 2] = 0;
                }
                else
                {
                    var s = reference.Offset(sx + x, sy + y);
                    for (var c = 0; c < 3; c++)
                        target.Pixels[t + c] = (byte)(255 - (255 - OverWhite(reference.Pixels[s + c], reference.Pixels[s + 3])) / 4);
                }
                target.Pixels[t + 3] = 255;
            }
    }

    private static Rgba Scale(Rgba source, int scale)
    {
        if (scale == 1)
            return source;
        var image = new Rgba(source.Width * scale, source.Height * scale);
        for (var y = 0; y < image.Height; y++)
            for (var x = 0; x < image.Width; x++)
                Array.Copy(source.Pixels, source.Offset(x / scale, y / scale), image.Pixels, image.Offset(x, y), 4);
        return image;
    }
}
