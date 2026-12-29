"""Exercise the exact artifact manifest code with local files and read-only stubs."""
from hashlib import sha256
import json
from pathlib import Path
import re
import runpy
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts/release-manifest.py"
exports = runpy.run_path(SCRIPT)
TAG, REPO, COMMIT = "v0.5.0", "soulsteads/soulsteads-agent-workboard", "a" * 40
PRODUCT = "soulsteads-agent-workboard"
MATRIX = {
    "linux-aarch64": [f"{PRODUCT}-linux-aarch64.tar.gz", f"{PRODUCT}_0.5.0-1_arm64.deb"],
    "linux-x86_64": [f"{PRODUCT}-linux-x86_64.tar.gz", f"{PRODUCT}_0.5.0-1_amd64.deb"],
    "macos-arm64": [f"{PRODUCT}-macos-arm64.tar.gz"],
    "macos-x86_64": [f"{PRODUCT}-macos-x86_64.tar.gz"],
}


class ReleaseAssets(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.payload = self.root / "dist"
        self.payload.mkdir()
        self.names = sorted(name for names in MATRIX.values() for name in names)
        for name in self.names:
            (self.payload / name).write_text("Synthetic asset " + name)

    def test_canonical_archive_ignores_ownership_mode_and_mtime(self):
        bundle = self.root / "forge"
        bundle.mkdir()
        binary = bundle / "soulsteads-workboard"
        binary.write_text("fixture binary")
        binary.chmod(0o711)
        a, b = self.root / "a.tar.gz", self.root / "b.tar.gz"
        exports["pack"](bundle, a, 1_725_000_000)
        binary.chmod(0o755)
        exports["pack"](bundle, b, 1_725_000_000)
        self.assertEqual(a.read_bytes(), b.read_bytes())
        with tarfile.open(b) as tar:
            member = tar.getmember("forge/soulsteads-workboard")
            self.assertEqual((member.uid, member.gid, member.mode), (0, 0, 0o755))
        with self.assertRaises(FileExistsError):
            exports["pack"](bundle, a, 1_725_000_000)

    def test_symlink_archive_is_refused_without_partial_output(self):
        bundle = self.root / "forge"
        bundle.mkdir()
        (bundle / "unexpected").symlink_to("/tmp")
        output = self.root / "no.tar.gz"
        with self.assertRaises(ValueError):
            exports["pack"](bundle, output, 1_725_000_000)
        self.assertFalse(output.exists())

    def test_manifest_is_exact_and_ordered(self):
        exports["generate_checksums"](TAG, self.payload)
        manifest = (self.payload / "SHA256SUMS").read_text()
        self.assertEqual([row.split()[1] for row in manifest.splitlines()], self.names)
        with self.assertRaises(ValueError):
            exports["generate_checksums"](TAG, self.payload)

    def test_unexpected_file_or_missing_file_is_refused(self):
        (self.payload / ".unverified").touch()
        with self.assertRaises(ValueError):
            exports["generate_checksums"](TAG, self.payload)
        (self.payload / ".unverified").unlink()
        (self.payload / self.names[0]).unlink()
        with self.assertRaises(ValueError):
            exports["generate_checksums"](TAG, self.payload)

    def release_fixtures(self):
        exports["generate_checksums"](TAG, self.payload)
        assets = [
            {"name": path.name, "state": "uploaded", "size": path.stat().st_size,
             "digest": "sha256:" + sha256(path.read_bytes()).hexdigest(),
             "browser_download_url": f"https://github.com/{REPO}/releases/download/{TAG}/{path.name}"}
            for path in self.payload.iterdir()
        ]
        return assets, (self.payload / "SHA256SUMS").read_bytes()

    def verify(self, assets, manifest, target=COMMIT):
        release = {"id": 42, "tag_name": TAG, "draft": False, "prerelease": False}
        ref = f"refs/tags/{TAG}"
        asset_url = f"https://github.com/{REPO}/releases/download/{TAG}/SHA256SUMS"
        with patch("subprocess.check_output", side_effect=[
            json.dumps(release), f"{'b' * 40}\t{ref}\n{target}\t{ref}^{{}}\n",
            json.dumps(assets), manifest,
        ]) as command:
            exports["verify_published"](TAG, REPO, "42", COMMIT)
        ops = [call.args[0] for call in command.call_args_list]
        self.assertEqual(ops[:3], [
            ["gh", "api", f"repos/{REPO}/releases/42"],
            ["git", "ls-remote", f"https://github.com/{REPO}.git", ref, ref + "^{}"],
            ["gh", "api", f"repos/{REPO}/releases/42/assets?per_page=100"],
        ])
        self.assertEqual(ops[3][0], "curl")
        self.assertEqual(ops[3][-1], asset_url)
        self.assertNotIn("--request", ops[3])
        self.assertNotIn("--data-binary", ops[3])

    def test_accepts_only_existing_exact_bytes_and_tag(self):
        assets, manifest = self.release_fixtures()
        self.verify(assets, manifest)
        with self.assertRaisesRegex(ValueError, "peel"):
            self.verify(assets, manifest, target="c"*40)
        with self.assertRaisesRegex(ValueError, "checksum manifest bytes"):
            self.verify(assets, manifest+b"\n")

    def test_no_missing_extra_or_inconsistent_payloads(self):
        assets, manifest = self.release_fixtures()
        with self.assertRaisesRegex(ValueError, "six release payloads"):
            self.verify(assets[:-1], manifest)
        payload = next(asset for asset in assets if asset["name"] != "SHA256SUMS")
        payload["digest"] = "sha256:" + "f"*64
        with self.assertRaisesRegex(ValueError, "must cover"):
            self.verify(assets, manifest)

    def matrix_fixtures(self, tag=TAG):
        staging = self.root / "matrix"
        staging.mkdir()
        for platform, payloads in MATRIX.items():
            folder = staging / f"workboard-{platform}"
            folder.mkdir()
            for original in payloads:
                name = original.replace("0.5.0-1", "0.5.0~rc.1+build-2-1") if tag != TAG else original
                (folder / name).write_bytes((self.payload / original).read_bytes())
            exports["generate_checksums"](tag, folder, platform)
        return staging

    def test_collects_four_platforms_and_one_manifest(self):
        staging = self.matrix_fixtures()
        output = self.root / "assets"
        exports["collect"](TAG, staging, output)
        self.assertEqual(sorted(path.name for path in output.iterdir()), sorted([*self.names, "SHA256SUMS"]))
        rows = (output / "SHA256SUMS").read_text().splitlines()
        self.assertEqual(rows, [f"{sha256((self.payload / name).read_bytes()).hexdigest()}  {name}"
                                for name in self.names])

    def test_collects_semver_prerelease_debs(self):
        tag = "v0.5.0-rc.1+build-2"
        staging = self.matrix_fixtures(tag)
        output = self.root / "assets"
        exports["collect"](tag, staging, output)
        for arch in ("amd64", "arm64"):
            self.assertTrue((output / f"{PRODUCT}_0.5.0~rc.1+build-2-1_{arch}.deb").is_file())
        self.assertEqual(exports["payloads"]("v0.5.0+build-2", "linux-aarch64")[1],
                         f"{PRODUCT}_0.5.0+build-2-1_arm64.deb")

    def test_rejects_inconsistent_matrix_payloads(self):
        for defect in ("missing-platform", "extra-platform", "missing-deb", "extra-deb",
                       "hidden", "changed", "missing-entry", "duplicate", "alternate-path",
                       "symlink", "wrong-version"):
            with self.subTest(defect=defect):
                staging = self.matrix_fixtures()
                part = staging / "workboard-linux-aarch64"
                archive, deb = (part / name for name in MATRIX["linux-aarch64"])
                manifest = part / "SHA256SUMS"
                tag = TAG
                if defect == "missing-platform":
                    (staging / "workboard-macos-arm64").rename(staging / "workboard-macos-arm64-held")
                elif defect == "extra-platform":
                    (staging / "workboard-linux-riscv64").mkdir()
                elif defect == "missing-deb":
                    deb.unlink()
                elif defect == "extra-deb":
                    (part / deb.name.replace("0.5.0", "0.4.1")).touch()
                elif defect == "hidden":
                    (part / ".unlisted").touch()
                elif defect == "changed":
                    archive.write_bytes(b"changed after checksums")
                elif defect == "missing-entry":
                    manifest.write_text("")
                elif defect == "duplicate":
                    manifest.write_text(manifest.read_text() * 2)
                elif defect == "alternate-path":
                    manifest.write_text(manifest.read_text().replace(archive.name, "./" + archive.name))
                elif defect == "symlink":
                    archive.unlink()
                    archive.symlink_to(self.payload / archive.name)
                elif defect == "wrong-version":
                    tag = "v0.4.1"
                output = self.root / "assets"
                with self.assertRaises(ValueError):
                    exports["collect"](tag, staging, output)
                self.assertFalse(output.exists())
                staging.rename(self.root / defect)

    @unittest.skipUnless((ROOT / ".github/workflows/release.yml").is_file(), "requires the source checkout workflow")
    def test_actions_build_native_packages_and_verify_release_read_only(self):
        workflow = (ROOT / ".github/workflows/release.yml").read_text()
        for runner in ("ubuntu-24.04", "ubuntu-24.04-arm", "macos-15-intel", "macos-15"):
            self.assertIn(f"runner: {runner},", workflow)
        self.assertIn("scripts/build-linux-bundle.sh", workflow)
        self.assertIn("scripts/build-macos-bundle.sh", workflow)
        self.assertIn("scripts/package-deb.py", workflow)
        self.assertIn("scripts/validate_release_first_run.py", workflow)
        self.assertIn("sudo apt-get install -y --no-install-recommends", workflow)
        self.assertIn("contents: read", workflow)
        self.assertNotIn("contents: write", workflow)
        self.assertNotIn("release upload", workflow)
        self.assertIn("verify-published", workflow)
        trigger = workflow.split("\non:\n", 1)[1].split("\npermissions:\n", 1)[0]
        self.assertNotIn("pull_request:", trigger)
        self.assertIn("workflow_dispatch:", trigger)
        self.assertIn("release:", trigger)
        builder = (ROOT / "scripts/build-macos-bundle.sh").read_text()
        self.assertIn("--bin soulsteads-workboard", builder)

    @unittest.skipUnless((ROOT / ".github/workflows/release.yml").is_file(), "requires the source checkout workflow")
    def test_manual_release_collects_all_native_platforms_before_published_verification(self):
        workflow = (ROOT / ".github/workflows/release.yml").read_text()
        trigger = workflow.split("\non:\n", 1)[1].split("\npermissions:\n", 1)[0]
        self.assertEqual(re.findall(r"(?m)^  ([a-z_]+):$", trigger), ["workflow_dispatch", "release"])
        self.assertIn("    types: [published]", trigger)
        build = workflow.split("\n  build:\n", 1)[1].split("\n  collect:\n", 1)[0]
        self.assertCountEqual(
            re.findall(r"platform: ([a-z0-9_-]+),", build),
            ["linux-x86_64", "linux-aarch64", "macos-x86_64", "macos-arm64"],
        )
        collect, verify = workflow.split("\n  collect:\n", 1)[1].split("\n  verify-published:\n", 1)
        self.assertIn("    needs: build", collect)
        self.assertIn("scripts/release-manifest.py collect", collect)
        manifest = runpy.run_path(str(ROOT / "scripts/release-manifest.py"))
        self.assertEqual(len(manifest["expected_names"]("v1.2.3")), 6)
        self.assertIn("    if: github.event_name == 'release' && github.event.action == 'published'", verify)
        self.assertIn("scripts/release-manifest.py verify-published", verify)


# The official 0.3.2 crate archives have no standalone license file, and
# carry the VCS identity used by the pinned upstream notice. This fixture
# models that published metadata with the real committed lock and notice.
class NativeNoticeSupplement(unittest.TestCase):
    crates = ("objc2-core-foundation", "objc2-system-configuration")
    revision = "7b1abfd750a2cacaea71d6a56ecfb83cb7de560b"
    notice_sha = "7f976f7e9cb2d87df7230606feb932c3f21ac0e664045a775b600046ff850c54"

    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.repo = self.root / "repo"
        self.repo.mkdir()
        (self.repo / "Cargo.lock").write_bytes((ROOT / "Cargo.lock").read_bytes())
        self.notice = self.repo / "third_party/cargo-notices/objc2-0.3.2/LICENSE.md"
        self.notice.parent.mkdir(parents=True)
        self.original = (ROOT / self.notice.relative_to(self.repo)).read_bytes()
        self.notice.write_bytes(self.original)
        self.collect = runpy.run_path(ROOT / "scripts/package_native_bundle.py")["package_notices"]
        self.metadata = {
            "resolve": {"root": "root", "nodes": [{"id": "root", "deps": []}]},
            "packages": [{"id": "root"}],
        }
        self.sources = {}
        for crate in self.crates:
            source = self.root / crate
            source.mkdir()
            self.sources[crate] = source
            # Actual published VCS identities; no standalone LICENSE member.
            (source / ".cargo_vcs_info.json").write_text(json.dumps({
                "git": {"sha1": self.revision}, "path_in_vcs": f"framework-crates/{crate}",
            }))
            (source / "Cargo.toml").write_text('[package]\nname = "' + crate + '"\n')
            self.metadata["packages"].append({
                "id": crate, "name": crate, "version": "0.3.2",
                "source": "registry+https://github.com/rust-lang/crates.io-index",
                "license": "Zlib OR Apache-2.0 OR MIT", "license_file": None,
                "manifest_path": str(source / "Cargo.toml"),
            })
            self.metadata["resolve"]["nodes"][0]["deps"].append(
                {"pkg": crate, "dep_kinds": [{"kind": None}]})
            self.metadata["resolve"]["nodes"].append({"id": crate, "deps": []})

    def package(self):
        metadata = self.root / "metadata.json"
        metadata.write_text(json.dumps(self.metadata))
        bundle = self.root / "bundle"
        bundle.mkdir()
        self.collect(metadata, self.repo, bundle)
        return bundle / "dependency-notices"

    def test_packages_exact_authoritative_notice_for_both_crates(self):
        self.assertEqual(sha256(self.original).hexdigest(), self.notice_sha)
        output = self.package()
        index = (output / "INDEX.tsv").read_text()
        for crate in self.crates:
            name = f"{crate}-0.3.2"
            self.assertEqual((output / name / "LICENSE.md").read_bytes(), self.original)
            origin = (output / name / "ORIGIN.txt").read_text()
            self.assertIn(f"https://static.crates.io/crates/{crate}/{name}.crate", origin)
            self.assertIn(self.revision, origin)
            self.assertIn(self.notice_sha, origin)
            self.assertIn(f"{name}\tZlib OR Apache-2.0 OR MIT\tLICENSE.md, ORIGIN.txt", index)

    def test_missing_notice_fails(self):
        self.notice.unlink()
        with self.assertRaisesRegex(ValueError, "Missing or unsafe supplemental notice"):
            self.package()

    def test_altered_notice_fails(self):
        self.notice.write_bytes(self.original + b"\n")
        with self.assertRaisesRegex(ValueError, "Incorrect supplemental notice checksum"):
            self.package()

    def test_symlink_notice_fails(self):
        self.notice.unlink()
        other = self.root / "outside.md"
        other.write_bytes(self.original)
        self.notice.symlink_to(other)
        with self.assertRaisesRegex(ValueError, "Missing or unsafe supplemental notice"):
            self.package()

    def test_wrong_vcs_origin_fails(self):
        (self.sources[self.crates[0]] / ".cargo_vcs_info.json").write_text(json.dumps({
            "git": {"sha1": "b" * 40}, "path_in_vcs": f"framework-crates/{self.crates[0]}",
        }))
        with self.assertRaisesRegex(ValueError, "Unexpected supplemental notice VCS provenance"):
            self.package()

    def test_missing_vcs_origin_fails(self):
        (self.sources[self.crates[0]] / ".cargo_vcs_info.json").unlink()
        with self.assertRaisesRegex(ValueError, "Missing supplemental notice VCS provenance"):
            self.package()

    def test_wrong_registry_fails(self):
        self.metadata["packages"][1]["source"] = "registry+https://invalid.example/index"
        with self.assertRaisesRegex(ValueError, "Unexpected supplemental notice package identity"):
            self.package()

    def test_wrong_lock_checksum_fails(self):
        lock = self.repo / "Cargo.lock"
        text = lock.read_text()
        known = "2a180dd8642fa45cdb7dd721cd4c11b1cadd4929ce112ebd8b9f5803cc79d536"
        self.assertIn(known, text)
        lock.write_text(text.replace(known, "b" * 64))
        with self.assertRaisesRegex(ValueError, "Unexpected supplemental notice lock identity"):
            self.package()

    def test_unknown_version_still_fails_closed(self):
        self.metadata["packages"][1]["version"] = "0.3.3"
        with self.assertRaisesRegex(ValueError, "No declared license or notice files"):
            self.package()

    def test_existing_native_license_remains_unchanged(self):
        # Linux or other crates with real notice files follow original path.
        crate = self.crates[0]
        native_notice = b"synthetic ordinary license fixture\n"
        (self.sources[crate] / "LICENSE").write_bytes(native_notice)
        output = self.package() / f"{crate}-0.3.2"
        self.assertEqual((output / "LICENSE").read_bytes(), native_notice)
        self.assertFalse((output / "ORIGIN.txt").exists())


if __name__ == "__main__":
    unittest.main()
