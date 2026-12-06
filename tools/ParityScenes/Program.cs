using System.Text.Json;
using Rustolonia.ParityScenes;

const string Usage = """
    Compares scene dumps of two cores written by rust/parity-scenes.

    ParityScenes --reference <dir> --candidate <dir> --out <dir>
                 [--scene A,B] [--tolerance 0.5] [--pixel-threshold 24]
                 [--min-pixels 8] [--max-crops 6]
                 [--baseline <file>] [--update-baseline] [--fail-on-new]

    Exit code: 0, or 1 with --fail-on-new when a finding is not in the baseline.
    """;

string? referenceDir = null, candidateDir = null, outDir = null, baselinePath = null;
HashSet<string>? only = null;
double tolerance = 0.5;
int threshold = 24, minPixels = 8, maxCrops = 6;
bool updateBaseline = false, failOnNew = false;

for (var i = 0; i < args.Length; i++)
{
    string Next() => i + 1 < args.Length ? args[++i] : throw new ArgumentException($"{args[i]} needs a value");
    switch (args[i])
    {
        case "--reference": referenceDir = Next(); break;
        case "--candidate": candidateDir = Next(); break;
        case "--out": outDir = Next(); break;
        case "--scene": only = Next().Split(',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries).ToHashSet(StringComparer.OrdinalIgnoreCase); break;
        case "--tolerance": tolerance = double.Parse(Next(), System.Globalization.CultureInfo.InvariantCulture); break;
        case "--pixel-threshold": threshold = int.Parse(Next()); break;
        case "--min-pixels": minPixels = int.Parse(Next()); break;
        case "--max-crops": maxCrops = int.Parse(Next()); break;
        case "--baseline": baselinePath = Next(); break;
        case "--update-baseline": updateBaseline = true; break;
        case "--fail-on-new": failOnNew = true; break;
        case "-h" or "--help": Console.WriteLine(Usage); return 0;
        default: Console.Error.WriteLine($"unknown argument {args[i]}\n\n{Usage}"); return 2;
    }
}
if (referenceDir is null || candidateDir is null || outDir is null)
{
    Console.Error.WriteLine(Usage);
    return 2;
}

var reference = RunInfo.Load(referenceDir);
var candidate = RunInfo.Load(candidateDir);
Directory.CreateDirectory(outDir);

var sceneNames = reference.Scenes.Keys.Union(candidate.Scenes.Keys)
    .Where(n => only is null || only.Contains(n))
    .Order(StringComparer.Ordinal)
    .ToList();

var findings = new List<Finding>();
var summaries = new List<SceneSummary>();
var pixelOptions = new PixelOptions(threshold, minPixels, maxCrops);
foreach (var scene in sceneNames)
{
    var before = findings.Count;
    var refError = reference.Error(scene);
    var candError = candidate.Error(scene);
    if (refError is not null || candError is not null)
    {
        findings.Add(new Finding(scene, Category.SceneFailed, scene, refError ?? "ok", candError ?? "ok"));
        summaries.Add(new SceneSummary(scene, findings.Count - before, 0, 0));
        continue;
    }

    var refTree = VisualNode.Load(Path.Combine(referenceDir, $"{scene}.json"));
    var candTree = VisualNode.Load(Path.Combine(candidateDir, $"{scene}.json"));
    findings.AddRange(TreeDiff.Compare(scene, refTree, candTree, tolerance));

    var pixels = PixelDiff.Compare(scene,
        Png.Read(Path.Combine(referenceDir, $"{scene}.png")),
        Png.Read(Path.Combine(candidateDir, $"{scene}.png")),
        refTree, pixelOptions, outDir);
    findings.AddRange(pixels.Findings);
    summaries.Add(new SceneSummary(scene, findings.Count - before, pixels.Compared, pixels.Differing));
}

var ordered = Report.Order(findings);
var baseline = baselinePath is null ? null : Report.LoadBaseline(baselinePath);
Report.Write(outDir, reference.Core, candidate.Core, summaries, ordered, baseline);

var newCount = baseline is null ? ordered.Count : ordered.Count(f => !baseline.Contains(f.Id));
Console.WriteLine($"{sceneNames.Count} scene(s), {ordered.Count} finding(s)" +
    (baseline is null ? "" : $", {newCount} not in the baseline") +
    $". Report: {Path.GetFullPath(Path.Combine(outDir, "report.md"))}");
foreach (var g in ordered.GroupBy(f => f.CategoryName))
    Console.WriteLine($"  {g.Key,-13} {g.Count()}");

if (updateBaseline && baselinePath is not null)
{
    Report.WriteBaseline(baselinePath, ordered);
    Console.WriteLine($"Baseline written: {baselinePath}");
    return 0;
}
if (failOnNew && newCount > 0)
{
    foreach (var f in ordered.Where(f => baseline is null || !baseline.Contains(f.Id)).Take(20))
        Console.Error.WriteLine($"new: {f.Id}: {f.Reference} -> {f.Candidate}");
    return 1;
}
return 0;

/// <summary>A core's run.json: which core ran and how each scene went.</summary>
internal sealed record RunInfo(string Core, Dictionary<string, string?> Scenes)
{
    public static RunInfo Load(string dir)
    {
        var path = Path.Combine(dir, "run.json");
        if (!File.Exists(path))
            throw new FileNotFoundException($"no run.json in {dir}: run rust/parity-scenes first", path);
        using var document = JsonDocument.Parse(File.ReadAllBytes(path));
        var root = document.RootElement;
        var scenes = new Dictionary<string, string?>(StringComparer.Ordinal);
        foreach (var s in root.GetProperty("scenes").EnumerateArray())
        {
            var ok = s.TryGetProperty("ok", out var o) && o.GetBoolean();
            scenes[s.GetProperty("name").GetString()!] = ok
                ? null
                : s.TryGetProperty("error", out var e) ? e.GetString() ?? "failed" : "failed";
        }
        return new RunInfo(root.GetProperty("core").GetString() ?? "?", scenes);
    }

    /// <summary>Why the scene cannot be compared on this core, or null.</summary>
    public string? Error(string scene) => Scenes.TryGetValue(scene, out var error) ? error : "not run";
}
