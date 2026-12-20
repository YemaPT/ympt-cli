"""Render actual dry-run output using the local integration fixture (no account)."""

import html
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tests"))
from integration import TestCLI, task


def capture():
    demo = TestCLI()
    demo.setUp()
    try:
        demo.s.tasks += [
            task("b" * 40, name="Series.02.mkv", progress=0.3),
            task("c" * 40, name="Series.03.mkv", state="checkingUP"),
        ]
        report = demo.cli("seed", "--dry-run", json_out=False)
        assert not demo.s.calls["download1"] and not demo.s.calls["add"]
        return report.strip().splitlines()
    finally:
        demo.doCleanups()


def render():
    rows = capture()
    height = 162 + 30 * (len(rows) - 1)
    svg = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 840 {height}" role="img" aria-labelledby="title desc">',
        '<title id="title">ympt seed --dry-run</title>',
        '<desc id="desc">合成数据预演，扫描三项，一个候选，未写入下载器。</desc>',
        f'<rect width="840" height="{height}" rx="16" fill="#101b29"/>',
        '<path d="M0 44H840" stroke="#283747"/>',
        '<g font-family="ui-monospace, Menlo, Consolas, monospace" font-size="16" fill="#dce6ef">',
        '<text x="26" y="28" fill="#91a7bd" font-size="13">ympt-cli  /  terminal</text>',
        '<text x="812" y="28" text-anchor="end" fill="#66dfbd" font-size="13">DRY RUN</text>',
        '<text x="26" y="81"><tspan fill="#66dfbd">$ </tspan>ympt seed --dry-run</text>',
    ]
    for index, row in enumerate(rows[:-1]):
        cells = row.split("\t")
        assert len(cells) == 7
        for x, value in zip([26, 123, 267, 395, 473, 586, 664], cells, strict=True):
            color = "#91a7bd" if index == 0 else "#dce6ef"
            if value == "cross-seed":
                color = "#66dfbd"
            if value == "pending":
                color = "#ffce86"
            svg.append(
                f'<text x="{x}" y="{120 + index * 30}" fill="{color}">{html.escape(value)}</text>'
            )
    svg.append(
        f'<text x="26" y="{height - 28}" xml:space="preserve">{html.escape(rows[-1])}</text>'
    )
    svg.append("</g></svg>")
    return "\n".join(svg) + "\n"


if __name__ == "__main__":
    Path("docs/public/terminal.svg").write_text(render(), encoding="utf-8")
