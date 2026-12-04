#!/usr/bin/env python3
"""Resolve signed, installed Alpine packages to immutable source checksums."""

import csv
import hashlib
import pathlib
import re
import subprocess
import sys


def installed_packages(text):
    packages = {}
    for record in text.strip().split("\n\n"):
        fields = {}
        for line in record.splitlines():
            if line[:2] in {"P:", "V:", "o:", "c:"}:
                key, value = line.split(":", 1)
                if key in fields:
                    raise ValueError(f"Duplicate installed package field: {line}")
                fields[key] = value
        if "P" in fields:
            if fields["P"] in packages:
                raise ValueError(f"Duplicate installed package: {fields['P']}")
            packages[fields["P"]] = fields
    return packages


def fetch_recipe(origin, commit):
    # Never source/evaluate APKBUILD: only read its literal version and checksums.
    return subprocess.run(
        ["curl", "--proto", "=https", "--tlsv1.2", "--fail", "--silent",
         "--show-error", "--location", "--retry", "5",
         f"https://raw.githubusercontent.com/alpinelinux/aports/{commit}/main/{origin}/APKBUILD"],
        check=True, capture_output=True, text=True,
    ).stdout


def resolve(manifest, packages, fetch=fetch_recipe):
    rows = []
    evidence = {}
    recipes = {}
    seen = set()
    for row in csv.reader(manifest.splitlines(), delimiter="\t"):
        if not row or row[0].startswith("#"):
            continue
        if (len(row) != 5 or row[0] in seen
                or not re.fullmatch(r"[0-9a-f]{128}", row[4])):
            raise ValueError(f"Invalid musl source entry: {row}")
        seen.add(row[0])
        archive, owner, old_version, source, digest = row
        if owner.startswith("xorg-"):
            rows.append(row)
            continue
        package = packages.get(owner, {})
        version, origin, commit = (package.get(key, "") for key in ("V", "o", "c"))
        if (not re.fullmatch(r"[A-Za-z0-9.+_]+-r[0-9]+", version)
                or not re.fullmatch(r"[a-z0-9][a-z0-9+_.-]*", origin)
                or not re.fullmatch(r"[0-9a-f]{40}", commit)):
            raise ValueError(f"Missing or invalid installed Alpine metadata for {owner}")
        key = (origin, commit)
        if key not in recipes:
            recipes[key] = fetch(origin, commit)
        recipe = recipes[key]
        upstream, revision = version.rsplit("-r", 1)
        for variable, expected in (("pkgver", upstream), ("pkgrel", revision)):
            values = re.findall(rf"^{variable}=['\"]?([A-Za-z0-9.+_]+)['\"]?$", recipe, re.M)
            if values != [expected]:
                raise ValueError(f"APKBUILD {variable} does not match {owner}={version} at {commit}")
        old_upstream = re.sub(r"-r[0-9]+$", "", old_version)
        if source.count(old_upstream) != 1:
            raise ValueError(f"Cannot identify upstream version in {source}")
        source = source.replace(old_upstream, upstream)
        blocks = re.findall(r'^sha512sums="([^"]*)"\s*$', recipe, re.M)
        if len(blocks) != 1 or any(
            not re.fullmatch(r"[0-9a-f]{128}  [A-Za-z0-9._+-]+", line.strip())
            for line in blocks[0].splitlines() if line.strip()
        ):
            raise ValueError(f"Missing literal SHA-512 checksums for {owner} at {commit}")
        hashes = re.findall(rf"^([0-9a-f]{{128}})  {re.escape(source)}$", blocks[0], re.M)
        if len(hashes) != 1:
            raise ValueError(f"Missing or ambiguous source checksum for {source} at {commit}")
        if version == old_version and hashes[0] != digest:
            raise ValueError(f"Source checksum changed without a package version change: {owner}")
        if version != old_version and owner not in evidence:
            print(f"Resolved Alpine update: {owner} {old_version} -> {version}", file=sys.stderr)
        evidence[owner] = f"# alpine-aport\t{owner}\t{origin}\t{commit}"
        rows.append([archive, owner, version, source, hashes[0]])
    if not rows:
        raise ValueError("Empty musl source manifest")
    baseline = hashlib.sha256(manifest.encode("utf-8")).hexdigest()
    return "\n".join([
        "# archive\towner\tversion\tsource\tsha512",
        f"# baseline-sha256\t{baseline}",
        *sorted(evidence.values()),
        *("\t".join(row) for row in rows),
        "",
    ])


def main():
    if len(sys.argv) != 3:
        raise SystemExit("Usage: resolve-linux-musl-sources.py <baseline-manifest> <output>")
    baseline, output = map(pathlib.Path, sys.argv[1:])
    try:
        manifest = baseline.read_bytes().decode("utf-8")
        packages = installed_packages(pathlib.Path("/lib/apk/db/installed").read_text())
        resolved = resolve(manifest, packages)
    except subprocess.CalledProcessError as error:
        raise SystemExit(f"Cannot fetch Alpine source metadata: {error}\n{error.stderr}") from error
    except (ValueError, OSError) as error:
        raise SystemExit(f"Cannot verify Alpine static dependencies: {error}") from error
    output.write_text(resolved, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
