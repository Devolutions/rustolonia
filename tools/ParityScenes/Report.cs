using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;

namespace Rustolonia.ParityScenes;

internal sealed record SceneSummary(string Name, int Findings, int Compared, int Differing)
{
    public double DifferingPercent => Compared == 0 ? 0 : 100.0 * Differing / Compared;
}

/// <summary>Writes report.md (for reading) and report.json (for tools and agents), and handles the baseline.</summary>
internal static class Report
{
    private static readonly JsonSerializerOptions Json = new()
    {
        WriteIndented = true,
        Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
    };

    /// <summary>The work queue order: worst category first, then the visuals with the most differing pixels.</summary>
    public static List<Finding> Order(IEnumerable<Finding> findings) => findings
        .OrderBy(f => f.Category)
        .ThenByDescending(f => f.Weight)
        .ThenBy(f => f.Scene, StringComparer.Ordinal)
        .ThenBy(f => f.Path, StringComparer.Ordinal)
        .ToList();

    public static HashSet<string> LoadBaseline(string path)
    {
        if (!File.Exists(path))
            return [];
        using var document = JsonDocument.Parse(File.ReadAllBytes(path));
        return document.RootElement.GetProperty("known").EnumerateArray()
            .Select(e => e.GetString() ?? "")
            .ToHashSet(StringComparer.Ordinal);
    }

    public static void WriteBaseline(string path, IEnumerable<Finding> findings)
    {
        var known = findings.Select(f => f.Id).Distinct().Order(StringComparer.Ordinal).ToList();
        Directory.CreateDirectory(System.IO.Path.GetDirectoryName(System.IO.Path.GetFullPath(path))!);
        File.WriteAllText(path, JsonSerializer.Serialize(new
        {
            comment = "Known differences between the .NET core and the Rust core. Regenerate with rust/parity-scenes.ps1 -UpdateBaseline.",
            known,
        }, Json) + "\n");
    }

    public static void Write(string outDir, string referenceCore, string candidateCore,
        IReadOnlyList<SceneSummary> scenes, IReadOnlyList<Finding> findings, ISet<string>? baseline)
    {
        bool IsNew(Finding f) => baseline is not null && !baseline.Contains(f.Id);
        var fixedIds = baseline is null
            ? []
            : baseline.Except(findings.Select(f => f.Id)).Order(StringComparer.Ordinal).ToList();

        File.WriteAllText(System.IO.Path.Combine(outDir, "report.json"), JsonSerializer.Serialize(new
        {
            reference = referenceCore,
            candidate = candidateCore,
            scenes = scenes.Select(s => new
            {
                name = s.Name,
                findings = s.Findings,
                pixelsCompared = s.Compared,
                pixelsDiffering = s.Differing,
                differingPercent = Math.Round(s.DifferingPercent, 2),
                diff = $"{s.Name}.diff.png",
            }),
            counts = findings.GroupBy(f => f.CategoryName).ToDictionary(g => g.Key, g => g.Count()),
            findings = findings.Select(f => new
            {
                id = f.Id,
                scene = f.Scene,
                category = f.CategoryName,
                path = f.Path,
                reference = f.Reference,
                candidate = f.Candidate,
                note = f.Note,
                weight = f.Weight,
                image = f.Image,
                isNew = baseline is null ? (bool?)null : IsNew(f),
            }),
            fixedSinceBaseline = fixedIds,
        }, Json) + "\n");

        var md = new StringBuilder();
        md.AppendLine("# Scene parity report");
        md.AppendLine();
        md.AppendLine($"Reference: `{referenceCore}` core. Candidate: `{candidateCore}` core. " +
            "Each scene is the same AXAML built through the same COM calls on both cores; " +
            "a finding is a difference in what the candidate core produced.");
        md.AppendLine();
        md.AppendLine("| Scene | Findings | Pixels differing | Diff |");
        md.AppendLine("|---|---:|---:|---|");
        foreach (var s in scenes)
            md.AppendLine($"| {s.Name} | {s.Findings} | {s.Differing} ({s.DifferingPercent:0.0}%) | [{s.Name}.diff.png]({s.Name}.diff.png) |");
        md.AppendLine();
        md.AppendLine("Totals by category: " + string.Join(", ",
            findings.GroupBy(f => f.Category).OrderBy(g => g.Key).Select(g => $"{g.First().CategoryName} {g.Count()}")) + ".");
        if (baseline is not null)
        {
            md.AppendLine();
            md.AppendLine($"Baseline: {findings.Count(IsNew)} new finding(s), {fixedIds.Count} fixed since the baseline.");
            foreach (var id in fixedIds)
                md.AppendLine($"- fixed: `{id}`");
        }
        md.AppendLine();
        md.AppendLine("## Findings");
        md.AppendLine();
        md.AppendLine("Worst first. A missing or extra visual is usually a template that differs; a size or position " +
            "difference is reported at the visual where it starts, relative to its parent. Pixel findings name the " +
            "deepest reference visual covering the differing pixels.");
        foreach (var group in findings.GroupBy(f => f.Scene).OrderBy(g => g.Key, StringComparer.Ordinal))
        {
            md.AppendLine();
            md.AppendLine($"### {group.Key}");
            md.AppendLine();
            md.AppendLine("| | Category | Visual | .NET | Rust | Note |");
            md.AppendLine("|---|---|---|---|---|---|");
            foreach (var f in group)
            {
                var flag = IsNew(f) ? "**new**" : "";
                var note = f.Image is null ? f.Note : $"{f.Note} [crop]({f.Image})";
                md.AppendLine($"| {flag} | {f.CategoryName} | `{f.Path}` | {Cell(f.Reference)} | {Cell(f.Candidate)} | {Cell(note)} |");
            }
        }
        File.WriteAllText(System.IO.Path.Combine(outDir, "report.md"), md.ToString());
    }

    private static string Cell(string text) => text.Replace("|", "\\|").Replace("\n", " ");
}
