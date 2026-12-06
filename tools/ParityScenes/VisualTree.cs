using System.Text.Json;

namespace Rustolonia.ParityScenes;

internal readonly record struct Box(double X, double Y, double Width, double Height)
{
    public double Right => X + Width;
    public double Bottom => Y + Height;

    public bool Contains(int px, int py) =>
        px + 0.5 >= X && px + 0.5 < Right && py + 0.5 >= Y && py + 0.5 < Bottom;

    public override string ToString() => $"[{X:0.##}, {Y:0.##}, {Width:0.##} x {Height:0.##}]";
}

/// <summary>One visual of a <c>DescribeVisualTree</c> dump.</summary>
internal sealed class VisualNode
{
    public required string Type { get; init; }
    public string? Name { get; init; }
    public IReadOnlyList<string> Classes { get; init; } = [];
    public IReadOnlyList<string> Pseudo { get; init; } = [];
    public Box Bounds { get; init; }
    public bool Visible { get; init; } = true;
    public double Opacity { get; init; } = 1;
    public string? Text { get; init; }

    /// <summary>The window's Content, where the comparison starts: the window chrome differs between the cores.</summary>
    public bool IsContent { get; init; }
    public List<VisualNode> Children { get; } = [];
    public VisualNode? Parent { get; private set; }

    /// <summary>Where the visual sits, for example <c>Window/StackPanel/Button[1]/ContentPresenter#PART_ContentPresenter</c>.</summary>
    public string Path { get; private set; } = "";

    /// <summary>The key children are aligned on: the type and the name.</summary>
    public string Key => Name is null ? Type : $"{Type}#{Name}";

    /// <summary>Position relative to the parent, so a shifted parent does not move every descendant.</summary>
    public Box Local => Parent is null
        ? Bounds
        : Bounds with { X = Bounds.X - Parent.Bounds.X, Y = Bounds.Y - Parent.Bounds.Y };

    public bool EffectivelyVisible => Visible && Opacity > 0 && (Parent?.EffectivelyVisible ?? true);

    public static VisualNode Load(string path)
    {
        using var document = JsonDocument.Parse(File.ReadAllBytes(path));
        var root = Parse(document.RootElement);
        root.AssignPaths(null, root.Key);
        // Name the content and its subtree from the window, whatever chrome sits between.
        if (root.Content is { } c)
            c.AssignPaths(c.Parent, $"{root.Key}/{c.Key}");
        return root;
    }

    public static VisualNode Parse(JsonElement e)
    {
        var bounds = e.GetProperty("bounds");
        var node = new VisualNode
        {
            Type = e.GetProperty("type").GetString() ?? "?",
            Name = e.TryGetProperty("name", out var n) && n.ValueKind == JsonValueKind.String ? n.GetString() : null,
            Classes = Strings(e, "classes"),
            Pseudo = Strings(e, "pseudo"),
            Bounds = new Box(bounds[0].GetDouble(), bounds[1].GetDouble(), bounds[2].GetDouble(), bounds[3].GetDouble()),
            Visible = !e.TryGetProperty("visible", out var v) || v.GetBoolean(),
            Opacity = e.TryGetProperty("opacity", out var o) ? o.GetDouble() : 1,
            Text = e.TryGetProperty("text", out var t) && t.ValueKind == JsonValueKind.String ? t.GetString() : null,
            IsContent = e.TryGetProperty("content", out var content) && content.ValueKind == JsonValueKind.True,
        };
        if (e.TryGetProperty("children", out var children))
            foreach (var child in children.EnumerateArray())
            {
                var parsed = Parse(child);
                // An internal visual no application can see: its children take its place.
                if (InternalTypes.Contains(parsed.Type))
                    node.Children.AddRange(parsed.Children);
                else
                    node.Children.Add(parsed);
            }
        return node;
    }

    /// <summary>Avalonia internals with no counterpart in the Rust core, such as the Viewbox's scaled container.</summary>
    private static readonly HashSet<string> InternalTypes = ["ViewboxContainer"];

    private static List<string> Strings(JsonElement e, string name) =>
        e.TryGetProperty(name, out var array) && array.ValueKind == JsonValueKind.Array
            ? array.EnumerateArray().Select(x => x.GetString() ?? "").ToList()
            : [];

    public void AssignPaths(VisualNode? parent, string path)
    {
        Parent = parent;
        Path = path;
        var seen = new Dictionary<string, int>();
        var totals = Children.GroupBy(c => c.Key).ToDictionary(g => g.Key, g => g.Count());
        foreach (var child in Children)
        {
            var index = seen.TryGetValue(child.Key, out var i) ? i : 0;
            seen[child.Key] = index + 1;
            var segment = totals[child.Key] > 1 ? $"{child.Key}[{index}]" : child.Key;
            child.AssignPaths(this, $"{path}/{segment}");
        }
    }

    public VisualNode? Content => Descendants().FirstOrDefault(d => d.IsContent);

    public IEnumerable<VisualNode> Descendants()
    {
        yield return this;
        foreach (var child in Children)
            foreach (var d in child.Descendants())
                yield return d;
    }

    /// <summary>The deepest effectively visible visual whose bounds contain the pixel.</summary>
    public VisualNode? HitTest(int x, int y)
    {
        if (!Visible || Opacity <= 0 || !Bounds.Contains(x, y))
            return null;
        for (var i = Children.Count - 1; i >= 0; i--)
        {
            var hit = Children[i].HitTest(x, y);
            if (hit is not null)
                return hit;
        }
        return this;
    }
}
