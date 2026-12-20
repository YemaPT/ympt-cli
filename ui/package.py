"""Pack the pinned NSH build for offline Rust/Docker builds. No install scripts."""

import gzip
import hashlib
import io
import subprocess
import sys
import tarfile
from pathlib import Path

root = Path(__file__).resolve().parent
bundle = root / "web.tar.gz"
source = hashlib.sha256()
for path in sorted(
    [
        *root.glob("*.tsx"),
        *root.glob("*.ts"),
        root / "nsh.json",
        root / "package.py",
        root / "logo.png",
        root / "NSH-LICENSE",
    ],
    key=lambda p: p.name,
):
    source.update(path.name.encode())
    data = path.read_bytes()
    source.update(data if path.suffix == ".png" else data.replace(b"\r\n", b"\n"))
stamp = root / "web.sha256"


def signature():
    return (
        source.hexdigest()
        + "\n"
        + hashlib.sha256(bundle.read_bytes()).hexdigest()
        + "\n"
    )


if "--check" in sys.argv:
    if signature() != stamp.read_text(encoding="utf-8"):
        sys.exit("Stale UI. Run python3 ui/package.py")
    sys.exit()

if not subprocess.check_output(["nsh", "--version"], text=True).startswith(
    "nsh 0.10.1 "
):
    sys.exit("Use NSH 0.10.1")
subprocess.run(["nsh", "package", "--target", "web"], cwd=root, check=True)
out = root / ".nsh/out/YMPT"
with (
    bundle.open("wb") as f,
    gzip.GzipFile(filename="", fileobj=f, mode="wb", mtime=0) as gz,
    tarfile.open(mode="w", fileobj=gz) as archive,
):
    license_file = root / "NSH-LICENSE"
    entry = tarfile.TarInfo("NSH-LICENSE")
    entry.size = license_file.stat().st_size
    archive.addfile(entry, io.BytesIO(license_file.read_bytes()))
    for p in sorted(out.rglob("*")):
        if not p.is_file() or p.suffix in {".gz", ".br"}:
            continue
        data = p.read_bytes()
        if p.name == "index.html":
            data = data.replace(b'lang="en"', b'lang="zh-CN"').replace(
                b"</head>", b'<link rel="icon" href="data:,"></head>'
            )
        entry = tarfile.TarInfo(p.relative_to(out).as_posix())
        entry.size = len(data)
        archive.addfile(entry, io.BytesIO(data))
stamp.write_text(signature())
print(bundle.stat().st_size, "bytes")
