using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text.Json;
using Avalonia.Projection.Ir;
using Xunit;

namespace Avalonia.Projection.Ir.Tests;

/// <summary>
/// Ties together the several independently-versioned identities this
/// repository publishes (the framework projection IR, the view-model schema,
/// the released ABI snapshot, the consumer manifest schema, the pinned
/// producer commit, and the additive producer patch set) into one
/// authoritative, machine-readable release record, and fails closed if any
/// of them drift out of sync with the actual source of truth.
/// </summary>
public class ReleaseManifestTests
{
    [Fact]
    public void Release_manifest_matches_the_actual_schema_and_producer_sources_of_truth()
    {
        var root = FindRepositoryRoot();
        using var manifest = JsonDocument.Parse(File.ReadAllText(Path.Combine(root, "rust", "release-manifest.json")));
        var element = manifest.RootElement;

        Assert.Equal(1, element.GetProperty("schemaVersion").GetInt32());
        Assert.False(string.IsNullOrWhiteSpace(element.GetProperty("rustoloniaVersion").GetString()));

        var schemas = element.GetProperty("schemas");
        Assert.Equal(ProjectionIr.CurrentVersion, schemas.GetProperty("projectionIr").GetInt32());
        Assert.Equal(ViewModelIr.CurrentVersion, schemas.GetProperty("viewModelIr").GetInt32());

        var consumerManifestSchema = JsonDocument.Parse(
            File.ReadAllText(Path.Combine(root, "rust", "consumer-app-manifest.schema.json")));
        var consumerManifestVersion = consumerManifestSchema.RootElement
            .GetProperty("properties").GetProperty("version").GetProperty("const").GetInt32();
        Assert.Equal(consumerManifestVersion, schemas.GetProperty("consumerAppManifest").GetInt32());

        Assert.False(schemas.TryGetProperty("abiBaseline", out _));

        var producerPin = element.GetProperty("producerPin").GetString();
        Assert.False(string.IsNullOrWhiteSpace(producerPin));
        Assert.Equal(Git(root, "rev-parse", "--verify", ":avalonia-src"), producerPin);
        Assert.Equal(producerPin, Git(Path.Combine(root, "avalonia-src"), "rev-parse", "--verify", "HEAD"));

        AssertPatches(root, element.GetProperty("patches"), "avalonia-patches/");

        // NSkia (the Rust core's Skia renderer) is pinned the same way: the
        // avalonia-nskia gitlink, plus the patches applied on top of it.
        var nskia = element.GetProperty("nskia");
        var nskiaPin = nskia.GetProperty("pin").GetString();
        Assert.False(string.IsNullOrWhiteSpace(nskiaPin));
        Assert.Equal(Git(root, "rev-parse", "--verify", ":avalonia-nskia"), nskiaPin);
        Assert.Equal(nskiaPin, Git(Path.Combine(root, "avalonia-nskia"), "rev-parse", "--verify", "HEAD"));
        Assert.Equal("https://github.com/AvaloniaUI/Avalonia.NSkia", nskia.GetProperty("remote").GetString());
        AssertPatches(root, nskia.GetProperty("patches"), "nskia-patches/");
    }

    private static void AssertPatches(string root, JsonElement list, string directory)
    {
        var patches = list.EnumerateArray().ToArray();
        Assert.NotEmpty(patches);
        foreach (var patch in patches)
        {
            var relativePath = patch.GetProperty("path").GetString()!;
            Assert.StartsWith(directory, relativePath);
            var patchPath = Path.Combine(root, relativePath.Replace('/', Path.DirectorySeparatorChar));
            Assert.True(File.Exists(patchPath), $"Release manifest references a missing patch file: {relativePath}");
            var actualHash = Convert.ToHexString(SHA256.HashData(File.ReadAllBytes(patchPath))).ToLowerInvariant();
            Assert.Equal(
                patch.GetProperty("sha256").GetString(),
                actualHash);
        }

        // Every patch in the directory is listed: one left out would not be applied.
        var listed = patches.Select(p => p.GetProperty("path").GetString()).ToHashSet();
        foreach (var file in Directory.GetFiles(Path.Combine(root, directory.TrimEnd('/')), "*.patch"))
        {
            var relativePath = directory + Path.GetFileName(file);
            Assert.True(listed.Contains(relativePath), $"{relativePath} is not listed in rust/release-manifest.json");
        }
    }

    private static string Git(string workingDirectory, params string[] arguments)
    {
        var startInfo = new ProcessStartInfo("git")
        {
            WorkingDirectory = workingDirectory,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            UseShellExecute = false,
        };
        foreach (var argument in arguments)
            startInfo.ArgumentList.Add(argument);

        using var process = Process.Start(startInfo)
            ?? throw new InvalidOperationException("Could not start git.");
        var output = process.StandardOutput.ReadToEnd();
        var error = process.StandardError.ReadToEnd();
        process.WaitForExit();
        Assert.True(process.ExitCode == 0, $"git {string.Join(" ", arguments)} failed: {error}");
        return output.Trim();
    }

    private static string FindRepositoryRoot()
    {
        for (var current = new DirectoryInfo(AppContext.BaseDirectory);
             current is not null;
             current = current.Parent)
        {
            var gitPath = Path.Combine(current.FullName, ".git");
            if (Directory.Exists(gitPath) || File.Exists(gitPath))
                return current.FullName;
        }

        throw new DirectoryNotFoundException("Could not locate repository root.");
    }
}
