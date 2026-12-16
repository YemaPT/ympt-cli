"""Package the seven smoke-tested artifacts and write the exact upload list."""

import os
import re
import tarfile
import zipfile
from pathlib import Path

DIST = Path("dist")
SUPPORT = {
    "docs/public/logo-128.png": Path("docs/public/logo-128.png"),
    "docs/public/terminal.svg": Path("docs/public/terminal.svg"),
    "LICENSE": Path("LICENSE"),
    "man/man1/ympt.1": DIST / "extras/man/man1/ympt.1",
}
for shell in ("bash", "zsh", "fish", "powershell"):
    name = f"completions/ympt.{shell}"
    SUPPORT[name] = DIST / "extras" / name


def prepare_readmes():
    # Preserve offline links within the package. Pin repository-only files to the tag.
    repo = os.environ["GITHUB_REPOSITORY"]
    version = os.environ["VERSION"]
    files = ("README.md", "README.en.md")

    def rewrite(match):
        target = match[1]
        if target in SUPPORT or target in files or target.startswith("https://"):
            return match[0]
        if not Path(target).is_file():
            raise ValueError(f"Broken README link: {target}")
        return f"](https://github.com/{repo}/blob/v{version}/{target})"

    for name in files:
        text = Path(name).read_text(encoding="utf-8")
        path = DIST / name
        path.write_text(re.sub(r"\]\(([^)]+)\)", rewrite, text), encoding="utf-8")
        SUPPORT[name] = path


def package(binary, asset):
    windows = binary.suffix == ".exe"
    files = {("ympt.exe" if windows else "ympt"): binary, **SUPPORT}
    if not all(src.is_file() and src.stat().st_size for src in files.values()):
        raise ValueError(f"Missing or empty input for {binary}")
    if sum(src.stat().st_size for src in files.values()) + 65536 > 64 << 20:
        raise ValueError(f"Archive too large for self-update: {binary}")
    if windows:
        path = DIST / f"ympt-{asset}.zip"
        with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for name, src in files.items():
                z.write(src, name)
    else:
        path = DIST / f"ympt-{asset}.tar.gz"
        with tarfile.open(path, "w:gz", format=tarfile.USTAR_FORMAT) as tar:
            for name, src in files.items():
                info = tar.gettarinfo(str(src), name)
                info.mode = 0o755 if name == "ympt" else 0o644
                with src.open("rb") as stream:
                    tar.addfile(info, stream)
    return path.name


if __name__ == "__main__":
    prepare_readmes()
    for system, os_name in [("unknown-linux-musl", "linux"), ("apple-darwin", "macos")]:
        for arch, cpu in [("x86_64", "x64"), ("aarch64", "arm64")]:
            print(package(DIST / f"ympt-{arch}-{system}", f"{os_name}-{cpu}"))
    print(package(DIST / "ympt-aarch64-pc-windows-msvc.exe", "windows-arm64-msvc"))
    for toolchain in ("msvc", "gnu"):
        print(
            package(
                DIST / f"ympt-x86_64-pc-windows-{toolchain}.exe",
                f"windows-x64-{toolchain}",
            )
        )
