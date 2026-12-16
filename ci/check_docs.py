"""Check VitePress output, including fragments and links from the repository homepage."""

import re
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import unquote, urljoin, urlsplit

ROOT = Path("docs/.vitepress/dist")
BASE = "https://yemapt.github.io/ympt-cli/"


class Document(HTMLParser):
    def __init__(self, source):
        super().__init__()
        self.ids = set()
        self.refs = []
        self.feed(source.read_text(encoding="utf-8"))

    def handle_starttag(self, tag, attrs):
        attr = dict(attrs)
        if "id" in attr:
            self.ids.add(attr["id"])
        if tag in ("img", "a"):
            ref = attr.get("src" if tag == "img" else "href")
            if ref:
                self.refs.append(ref)


pages = {file: Document(file) for file in ROOT.rglob("*.html")}
errors = []


def check(source, url):
    if not url.startswith(BASE):
        if url.startswith("https://yemapt.github.io/"):
            errors.append(f"{source} points outside the project: {url}")
        return
    target = urlsplit(url[len(BASE) :])
    dest = ROOT / unquote(target.path)
    if dest.is_dir():
        dest /= "index.html"
    if not dest.is_file() or (
        target.fragment
        and dest in pages
        and unquote(target.fragment) not in pages[dest].ids
    ):
        errors.append(f"{source}: {url}")


if ROOT / "index.html" not in pages:
    raise SystemExit("Build the docs before checking links")
for file, doc in pages.items():
    for ref in doc.refs:
        check(file, urljoin(BASE + file.relative_to(ROOT).as_posix(), ref))
for file in [Path("README.md"), Path("README.en.md")]:
    for ref in re.findall(r"\]\(([^)]+)\)", file.read_text(encoding="utf-8")):
        if ref.startswith("https://"):
            check(file, ref)
        elif not Path(ref).is_file():
            errors.append(f"{file}: {ref}")
if errors:
    raise SystemExit("\n".join(errors))
print(f"Checked {len(pages)} HTML files and both READMEs")
