#!/usr/bin/env python3
"""Package a native Workboard executable with its notices and deterministic checksums."""
import argparse
import hashlib
import json
import re
import shutil
import stat
import sys
import tomllib
import zipfile
from pathlib import Path

LEGAL = re.compile(r"(license|licence|copying|copyright|notice|patents|unlicense)(?:$|[._-])", re.I)


# The upstream 0.3.2 framework crates omit the repository's license file from
# their published archives. Only these exact locked crates may use the pinned
# upstream text; the full upstream Apple SDK caveat must remain intact.
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
OBJC2_REVISION = "7b1abfd750a2cacaea71d6a56ecfb83cb7de560b"
OBJC2_NOTICE_SHA256 = "7f976f7e9cb2d87df7230606feb932c3f21ac0e664045a775b600046ff850c54"
OBJC2_ARCHIVES = {
    "objc2-core-foundation": "2a180dd8642fa45cdb7dd721cd4c11b1cadd4929ce112ebd8b9f5803cc79d536",
    "objc2-system-configuration": "7216bd11cbda54ccabcab84d523dc93b858ec75ecfb3a7d89513fa22464da396",
}


def verified_objc2_notice(package, source, repo_root):
    crate = package["name"]
    name = f"{crate}-{package['version']}"
    archive_sha = OBJC2_ARCHIVES.get(crate)
    if archive_sha is None or package["version"] != "0.3.2":
        raise ValueError(f"No declared license or notice files for {name}")
    if (package.get("source") != REGISTRY
            or package.get("license") != "Zlib OR Apache-2.0 OR MIT"
            or package.get("license_file") is not None):
        raise ValueError(f"Unexpected supplemental notice package identity: {name}")

    locked = tomllib.loads((repo_root / "Cargo.lock").read_text())
    matches = [item for item in locked["package"]
               if item["name"] == crate and item["version"] == "0.3.2"]
    if (len(matches) != 1 or matches[0].get("source") != REGISTRY
            or matches[0].get("checksum") != archive_sha):
        raise ValueError(f"Unexpected supplemental notice lock identity: {name}")

    vcs_path = source / ".cargo_vcs_info.json"
    if (not vcs_path.is_file() or vcs_path.is_symlink()
            or vcs_path.resolve().parent != source):
        raise ValueError(f"Missing supplemental notice VCS provenance: {name}")
    vcs = json.loads(vcs_path.read_text())
    if vcs != {"git": {"sha1": OBJC2_REVISION},
               "path_in_vcs": f"framework-crates/{crate}"}:
        raise ValueError(f"Unexpected supplemental notice VCS provenance: {name}")

    notice_path = repo_root / "third_party/cargo-notices/objc2-0.3.2/LICENSE.md"
    if (not notice_path.is_file() or notice_path.is_symlink()
            or notice_path.resolve() != repo_root.resolve() / notice_path.relative_to(repo_root)):
        raise ValueError(f"Missing or unsafe supplemental notice: {name}")
    notice = notice_path.read_bytes()
    if hashlib.sha256(notice).hexdigest() != OBJC2_NOTICE_SHA256:
        raise ValueError(f"Incorrect supplemental notice checksum: {name}")

    # Provenance only, not an additional license or legal conclusion.
    origin = (
        f"Crate: {name}\n"
        f"Registry archive: https://static.crates.io/crates/{crate}/{name}.crate\n"
        f"Archive SHA-256 (Cargo.lock): {archive_sha}\n"
        f"Published VCS path: {vcs['path_in_vcs']}\n"
        f"Upstream notice: https://github.com/madsmtm/objc2/blob/{OBJC2_REVISION}/LICENSE.md\n"
        f"Notice SHA-256: {OBJC2_NOTICE_SHA256}\n"
    ).encode("utf-8")
    return notice, origin


def package_notices(metadata_path, repo_root, bundle):
    metadata = json.loads(Path(metadata_path).read_text())
    resolve = metadata["resolve"]
    nodes = {node["id"]: node for node in resolve["nodes"]}
    packages = {package["id"]: package for package in metadata["packages"]}
    root = resolve["root"]
    selected = set()
    pending = [root]
    while pending:
        package_id = pending.pop()
        if package_id in selected:
            continue
        selected.add(package_id)
        pending.extend(dep["pkg"] for dep in nodes[package_id]["deps"]
                       if any(kind["kind"] != "dev" for kind in dep["dep_kinds"]))

    notices = bundle / "dependency-notices"
    notices.mkdir()
    rows = []
    for package_id in sorted(selected - {root}):
        package = packages[package_id]
        source = Path(package["manifest_path"]).parent.resolve()
        name = f"{package['name']}-{package['version']}"
        target = notices / name
        files = {path for path in source.rglob("*")
                 if path.is_file() and LEGAL.match(path.name) and path.suffix != ".rs"}
        if package["license_file"]:
            files.add(source / package["license_file"])
        if not files:
            notice, origin = verified_objc2_notice(package, source, repo_root)
            target.mkdir(parents=True, exist_ok=False)
            (target / "LICENSE.md").write_bytes(notice)
            (target / "ORIGIN.txt").write_bytes(origin)
            rows.append(f"{name}\t{package['license']}\tLICENSE.md, ORIGIN.txt\n")
            continue
        copied = []
        for path in sorted(files):
            relative = path.relative_to(source)
            if ".." in relative.parts or not path.resolve().is_relative_to(source):
                raise ValueError(f"License file outside crate: {name}")
            if not path.read_bytes().strip():
                raise ValueError(f"Empty license file for {name}: {relative}")
            destination = target / relative
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, destination)
            copied.append(relative.as_posix())
        rows.append(f"{name}\t{package['license'] or 'See packaged license file'}\t{', '.join(copied)}\n")
    (notices / "INDEX.tsv").write_text(
        "Crate\tDeclared license\tBundled notice files\n" + "".join(rows)
    )


def sha256(path):
    digest = hashlib.sha256()
    with Path(path).open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def create_bundle(binary, metadata_path, repo_root, output_dir, bundle_name):
    binary, repo_root, output_dir = Path(binary), Path(repo_root), Path(output_dir)
    bundle = output_dir / bundle_name
    bundle.mkdir(parents=True)
    executable = bundle / "soulsteads-workboard"
    shutil.copyfile(binary, executable)
    executable.chmod(0o755)
    for notice in ("LICENSE", "NOTICE"):
        shutil.copyfile(repo_root / notice, bundle / notice)
    package_notices(metadata_path, repo_root, bundle)

    archive = output_dir / f"{bundle_name}.zip"
    fixed_time = (1980, 1, 1, 0, 0, 0)
    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as output:
        for path in sorted(p for p in bundle.rglob("*") if p.is_file()):
            relative = path.relative_to(output_dir).as_posix()
            info = zipfile.ZipInfo(relative, fixed_time)
            mode = 0o755 if path == executable else 0o644
            info.external_attr = (stat.S_IFREG | mode) << 16
            info.compress_type = zipfile.ZIP_DEFLATED
            output.writestr(info, path.read_bytes(), compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
    checksum_lines = [f"{sha256(archive)}  {archive.name}\n",
                      f"{sha256(executable)}  {bundle_name}/soulsteads-workboard\n"]
    (output_dir / "SHA256SUMS").write_text("".join(checksum_lines))
    return archive


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--metadata", required=True)
    parser.add_argument("--repo-root", required=True)
    parser.add_argument("--output-dir", required=True)
    parser.add_argument("--bundle-name", required=True)
    args = parser.parse_args()
    try:
        print(create_bundle(args.binary, args.metadata, args.repo_root, args.output_dir, args.bundle_name))
    except (OSError, KeyError, ValueError, json.JSONDecodeError) as error:
        print(f"package_native_bundle: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
