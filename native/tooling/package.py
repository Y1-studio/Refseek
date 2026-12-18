"""Package the Windows Desktop release with its exact runtime and license files."""
import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import shutil
import zipfile

ROOT = Path(__file__).resolve().parents[1]


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def resource_files(assets):
    expected = json.loads((ROOT / "resource-lock.json").read_text(encoding="utf-8"))["files"]
    # The release lock includes the notices for the dependencies in Cargo.lock.
    # Never sweep an application directory or a user's library into the archive.
    for name, record in sorted(expected.items()):
        parts = PurePosixPath(name).parts
        if not parts or parts[0] != "assets" or ".." in parts or "\\" in name or ":" in name:
            raise ValueError(f"Invalid resource path {name!r}")
        path = assets.joinpath(*parts[1:])
        if path.resolve() != path or not path.is_file():
            raise ValueError(f"Missing resource or unexpected link at {path}")
        if path.stat().st_size != record["size"] or digest(path) != record["sha256"]:
            raise ValueError(f"Resource verification failed for {name}")
        yield name, path, record["sha256"]


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary", type=Path, default=ROOT / "target/x86_64-pc-windows-gnu/release/semantic-search-native.exe")
    p.add_argument("--output", type=Path, default=ROOT / "Refseek-Desktop.exe")
    p.add_argument("--assets", type=Path, default=ROOT / "assets")
    args = p.parse_args()
    binary, output = args.binary.resolve(), args.output.resolve()
    if binary == output or output.suffix.lower() != ".exe":
        raise ValueError("Choose a separate output EXE")
    bundle = list(resource_files(args.assets.resolve()))
    hashes = {name: sha for name, _, sha in bundle}
    pdf = json.loads((ROOT / "resources/pdf-text-runtime.json").read_text(encoding="utf-8"))
    if hashes.get("assets/" + pdf["file"]) != pdf["sha256"]:
        raise ValueError("PDF text library does not match this release")
    output.parent.mkdir(exist_ok=True, parents=True)
    pending = output.with_suffix(".building.exe")
    with binary.open("rb") as inp, pending.open("xb") as out:
        shutil.copyfileobj(inp, out)
    with zipfile.ZipFile(pending, "a", compression=zipfile.ZIP_DEFLATED, compresslevel=1,
                         allowZip64=True, strict_timestamps=False) as archive:
        archive.writestr("bundle-manifest.json", json.dumps(hashes, sort_keys=True))
        for name, path, _ in bundle:
            archive.write(path, name)
    with zipfile.ZipFile(pending) as archive:
        for name, _, sha in bundle:
            with archive.open(name) as stream:
                if hashlib.file_digest(stream, "sha256").hexdigest() != sha:
                    raise ValueError(f"Archive integrity check failed for {name}")
    pending.replace(output)
    print(json.dumps({"file": output.name, "bytes": output.stat().st_size,
                      "sha256": digest(output), "rust_sha256": digest(binary),
                      "resources": len(bundle)}, indent=2))


if __name__ == "__main__":
    main()
