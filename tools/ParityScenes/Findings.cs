namespace Rustolonia.ParityScenes;

/// <summary>Kinds of difference, most severe first.</summary>
internal enum Category
{
    /// <summary>The scene did not run on one side.</summary>
    SceneFailed,
    /// <summary>The window sizes differ, so the images cannot be compared.</summary>
    ImageSize,
    /// <summary>A visual .NET has (often a template part) that Rust lacks.</summary>
    Missing,
    /// <summary>A visual Rust has that .NET lacks.</summary>
    Extra,
    /// <summary>The visual's size differs.</summary>
    Size,
    /// <summary>The visual's position inside its parent differs.</summary>
    Position,
    /// <summary>IsVisible differs.</summary>
    Visibility,
    /// <summary>The rendered pixels of a visual differ.</summary>
    Pixels,
    /// <summary>Opacity differs.</summary>
    Opacity,
    /// <summary>Style classes differ.</summary>
    Classes,
    /// <summary>Pseudo-classes differ (:checked, :disabled, ...).</summary>
    Pseudo,
    /// <summary>The displayed text differs.</summary>
    Text,
}

internal sealed record Finding(
    string Scene,
    Category Category,
    string Path,
    string Reference,
    string Candidate,
    string Note = "")
{
    /// <summary>Stable across runs, for the baseline.</summary>
    public string Id => $"{Scene}|{CategoryName}|{Path}";

    public string CategoryName => Category switch
    {
        Category.SceneFailed => "scene-failed",
        Category.ImageSize => "image-size",
        _ => Category.ToString().ToLowerInvariant(),
    };

    /// <summary>Set for pixel findings: the crop image, relative to the report.</summary>
    public string? Image { get; init; }

    /// <summary>Pixel findings: how many pixels differ.</summary>
    public int Weight { get; init; }
}
