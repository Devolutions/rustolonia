#!/usr/bin/env python3
"""Offline regressions for installed Alpine package/source resolution."""

import hashlib
import pathlib
import runpy
import unittest
from unittest.mock import Mock


MODULE = runpy.run_path(str(pathlib.Path(__file__).resolve().parents[1] / "resolve-linux-musl-sources.py"))
COMMIT = "a" * 40
OLD_HASH = "b" * 128
NEW_HASH = "c" * 128
BASELINE = (
    f"libssl.a\topenssl-libs-static\t3.5.9-r1\topenssl-3.5.9.tar.gz\t{OLD_HASH}\n"
    f"libcrypto.a\topenssl-libs-static\t3.5.9-r1\topenssl-3.5.9.tar.gz\t{OLD_HASH}\n"
    f"libXau.a\txorg-libxau\t1.0.12\tlibXau-1.0.12.tar.xz\t{OLD_HASH}\n"
)


def package(version):
    return MODULE["installed_packages"](
        f"P:openssl-libs-static\nV:{version}\no:openssl\nc:{COMMIT}\n\n"
        "P:unrelated\nV:1-r0\nF:usr/lib\nR:ignored\n"
    )


def recipe(version, digest=NEW_HASH):
    upstream, revision = version.rsplit("-r", 1)
    return (
        f"pkgver={upstream}\npkgrel={revision}\n"
        f'sha512sums="\n{digest}  openssl-{upstream}.tar.gz\n"\n'
    )


class MuslSourceTests(unittest.TestCase):
    def test_upstream_and_revision_updates_preserve_inventory_and_record_sources(self):
        for version in ("3.5.10-r0", "3.5.9-r2"):
            with self.subTest(version=version):
                fetch = Mock(return_value=recipe(version))
                result = MODULE["resolve"](BASELINE, package(version), fetch)
                upstream = version.rsplit("-r", 1)[0]
                expected = (
                    "# archive\towner\tversion\tsource\tsha512\n"
                    f"# baseline-sha256\t{hashlib.sha256(BASELINE.encode()).hexdigest()}\n"
                    f"# alpine-aport\topenssl-libs-static\topenssl\t{COMMIT}\n"
                    f"libssl.a\topenssl-libs-static\t{version}\topenssl-{upstream}.tar.gz\t{NEW_HASH}\n"
                    f"libcrypto.a\topenssl-libs-static\t{version}\topenssl-{upstream}.tar.gz\t{NEW_HASH}\n"
                    f"libXau.a\txorg-libxau\t1.0.12\tlibXau-1.0.12.tar.xz\t{OLD_HASH}\n"
                )
                self.assertEqual(result, expected)
                fetch.assert_called_once_with("openssl", COMMIT)

    def test_unchanged_package_rechecks_baseline_checksum(self):
        result = MODULE["resolve"](
            BASELINE, package("3.5.9-r1"), Mock(return_value=recipe("3.5.9-r1", OLD_HASH)),
        )
        self.assertIn(f"3.5.9-r1\topenssl-3.5.9.tar.gz\t{OLD_HASH}", result)
        with self.assertRaisesRegex(ValueError, "checksum changed without"):
            MODULE["resolve"](
                BASELINE, package("3.5.9-r1"), Mock(return_value=recipe("3.5.9-r1")),
            )

    def test_missing_package_or_invalid_commit_cannot_fetch_metadata(self):
        for packages in ({}, {"openssl-libs-static": {"V": "3.5.10-r0", "o": "../other", "c": COMMIT}},
                         {"openssl-libs-static": {"V": "3.5.10-r0", "o": "openssl", "c": "master"}}):
            with self.subTest(packages=packages):
                fetch = Mock()
                with self.assertRaisesRegex(ValueError, "installed Alpine metadata"):
                    MODULE["resolve"](BASELINE, packages, fetch)
                fetch.assert_not_called()

    def test_mismatched_recipe_or_missing_ambiguous_checksums_fail_closed(self):
        valid = recipe("3.5.10-r0")
        for text in (
            recipe("3.5.9-r1"),
            valid.replace("pkgrel=0", "pkgrel=1"),
            valid.replace(NEW_HASH, "SKIP"),
            valid.replace("openssl-3.5.10.tar.gz", "other.tar.gz"),
            valid.replace(f"{NEW_HASH}  ", f"{NEW_HASH}  openssl-3.5.10.tar.gz\n{OLD_HASH}  "),
            valid.replace('sha512sums="', 'sha512sums="$(echo injected)'),
        ):
            with self.subTest(recipe=text):
                with self.assertRaises(ValueError):
                    MODULE["resolve"](BASELINE, package("3.5.10-r0"), Mock(return_value=text))

    def test_duplicate_installed_package_or_manifest_archive_is_rejected(self):
        with self.assertRaisesRegex(ValueError, "Duplicate installed package"):
            MODULE["installed_packages"]("P:openssl-libs-static\n\nP:openssl-libs-static")
        with self.assertRaisesRegex(ValueError, "Invalid musl source entry"):
            MODULE["resolve"](
                BASELINE + BASELINE, package("3.5.10-r0"), Mock(return_value=recipe("3.5.10-r0")),
            )


if __name__ == "__main__":
    unittest.main()
