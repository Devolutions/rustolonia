#!/usr/bin/env python3
"""Compiles a Rust app into the prebuilt Rustolonia NetWasm browser host.

Usage:
    python3 build-site.py <rust-staticlib.a> <output-dir> <rustolonia-version> <abi-sha256>

The Rust app is a wasm32-unknown-emscripten staticlib exporting
`rustolonia_main`. This script runs `dotnet publish` on the host project in
this directory, which compiles the packaged host, Avalonia and the BCL with
NetWasm (https://www.netwasm.com/) into one WebAssembly module with the Rust
app linked in, and writes a static site to <output-dir>.

It needs the .NET SDK (`dotnet` on PATH, or DOTNET) at 10.0.303 or newer;
the NetWasm SDK and the host's NuGet packages restore from NuGet. Neither
Avalonia's source, an Emscripten SDK nor a .NET workload is needed. A first
Release compile takes about 50 minutes; the compiler's cache lives in
<output-dir>'s parent under .rustolonia-netwasm-work and makes later builds
faster. RUSTOLONIA_NETWASM_OPTIMIZATION=O0 compiles without optimization,
which is faster but makes a larger, slower module.

The output directory is owned by this script: it may be replaced on later
builds, and an existing directory without its ownership marker is refused.
"""

import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import sys
import tempfile

KIND = "rustolonia-netwasm-host"
PROJECT = "Avalonia.Host.NetWasm.csproj"
OWNER_FILE = ".rustolonia-browser-site"
OWNER_TEXT = "rustolonia-browser-site-v1"
WORK_DIRECTORY = ".rustolonia-netwasm-work"


def fail(message):
    raise SystemExit(f"error: {message}")


def sha256_file(path):
    hasher = hashlib.sha256()
    with open(path, "rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            hasher.update(block)
    return hasher


def load_manifest(root, version, abi):
    try:
        manifest = json.loads((root / "host-manifest.json").read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        fail(f"cannot read the NetWasm host manifest: {error}")
    if manifest.get("schemaVersion") != 1 or manifest.get("kind") != KIND:
        fail("unsupported NetWasm host manifest")
    if manifest.get("version") != version:
        fail(f"host version {manifest.get('version')!r} does not match rustolonia-sys {version!r}")
    if not re.fullmatch(r"[0-9a-f]{64}", abi) or manifest.get("abiFingerprint") != abi:
        fail("the host ABI fingerprint does not match rustolonia-sys")
    return manifest


def verify_inventory(root, manifest):
    """Every file is listed with its SHA-256; nothing else is present."""
    entries = manifest.get("files")
    if not isinstance(entries, list) or not entries:
        fail("the NetWasm host manifest has no file inventory")
    expected = set()
    for entry in entries:
        name, digest = entry.get("name"), entry.get("sha256")
        if not isinstance(name, str) or not isinstance(digest, str) or not re.fullmatch(r"[0-9a-f]{64}", digest):
            fail("invalid NetWasm host file entry")
        relative = PurePosixPath(name)
        if relative.is_absolute() or "\\" in name or any(part in {"", ".", ".."} for part in relative.parts):
            fail(f"invalid NetWasm host file path: {name!r}")
        if name in expected or name == "host-manifest.json":
            fail(f"duplicate or reserved NetWasm host file: {name!r}")
        expected.add(name)
        path = root.joinpath(*relative.parts)
        if any(root.joinpath(*relative.parts[:i]).is_symlink() for i in range(1, len(relative.parts) + 1)):
            fail(f"symbolic links are not allowed in the NetWasm host: {name!r}")
        try:
            actual = sha256_file(path).hexdigest()
        except OSError as error:
            fail(f"cannot read NetWasm host file {name!r}: {error}")
        if actual != digest:
            fail(f"checksum mismatch for NetWasm host file {name!r}")
    actual = set()
    for directory, dirs, files in os.walk(root, followlinks=False):
        for name in dirs + files:
            path = Path(directory) / name
            if path.is_symlink():
                fail(f"symbolic links are not allowed in the NetWasm host: {path}")
        for name in files:
            relative = (Path(directory) / name).relative_to(root).as_posix()
            if relative != "host-manifest.json" and not relative.startswith("__pycache__/"):
                actual.add(relative)
    if actual != expected:
        fail(f"NetWasm host file inventory differs: missing={sorted(expected - actual)}, "
             f"extra={sorted(actual - expected)}")


def find_dotnet():
    dotnet = os.environ.get("DOTNET") or shutil.which("dotnet")
    if not dotnet:
        fail("dotnet was not found; install the .NET SDK 10.0.303 or newer, or set DOTNET")
    return dotnet


def is_owned(path):
    marker = path / OWNER_FILE
    return (path.is_dir() and not path.is_symlink() and marker.is_file() and not marker.is_symlink()
            and marker.read_text(encoding="utf-8").strip() == OWNER_TEXT)


def main(argv):
    if len(argv) != 5:
        print(__doc__, file=sys.stderr)
        return 2
    app_library, output, version, abi = Path(argv[1]).resolve(), Path(argv[2]).resolve(), argv[3], argv[4]
    root = Path(__file__).resolve().parent
    manifest = load_manifest(root, version, abi)
    verify_inventory(root, manifest)
    if not app_library.is_file():
        fail(f"the Rust static library does not exist: {app_library}")
    if (output.exists() or output.is_symlink()) and not is_owned(output):
        fail(f"refusing to replace a directory not created by this script: {output}")
    optimization = os.environ.get("RUSTOLONIA_NETWASM_OPTIMIZATION")
    if optimization is not None and not re.fullmatch(r"O[0-3sz]", optimization):
        fail("RUSTOLONIA_NETWASM_OPTIMIZATION must be one of O0, O1, O2, O3, Os or Oz")

    dotnet = find_dotnet()
    output.parent.mkdir(parents=True, exist_ok=True)
    # NetWasm's intermediate files and compiler cache, outside the verified kit.
    work = output.parent / WORK_DIRECTORY
    stage = Path(tempfile.mkdtemp(prefix=".rustolonia-browser-stage-", dir=output.parent))
    try:
        site = stage / "site"
        command = [dotnet, "publish", str(root / PROJECT), "--nologo", "-c", "Release",
                   "--artifacts-path", str(work), "-o", str(site),
                   f"-p:RustoloniaBrowserApp={app_library}"]
        if optimization:
            command.append(f"-p:NetWasmOptimization={optimization}")
        print("+ " + " ".join(command), file=sys.stderr, flush=True)
        subprocess.run(command, check=True)
        if not (site / "index.html").is_file() or not (site / "browser").is_dir():
            fail(f"dotnet publish did not write the NetWasm site to {site}")
        (site / OWNER_FILE).write_text(OWNER_TEXT + "\n", encoding="utf-8")

        previous = stage / "previous"
        if output.exists():
            output.rename(previous)
        try:
            site.rename(output)
        except OSError:
            if previous.exists():
                previous.rename(output)
            raise
    finally:
        shutil.rmtree(stage, ignore_errors=True)
    print(f"Browser app: {output}")
    print("Serve it with a static file server that sends .mjs files as text/javascript, and with "
          "Brotli compression to keep the download small.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
