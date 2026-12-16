"""Exercise the preview installer with a native fixture before building the CLI."""

import os
import subprocess
import tempfile
from pathlib import Path

with tempfile.TemporaryDirectory() as tmp:
    binary = Path(tmp) / ("ympt.exe" if os.name == "nt" else "ympt")
    subprocess.run(
        ["rustc", "-", "-o", str(binary)],
        input=b"""fn main() {
            assert_eq!(std::env::args().nth(1).as_deref(), Some("--version"));
            println!("ympt 0.1.0-dev.1.g1234567");
        }""",
        check=True,
    )
    installer = (
        ["pwsh", "-NoProfile", "-File", "tests/install.ps1"]
        if os.name == "nt"
        else ["sh", "tests/install.sh"]
    )
    subprocess.run(installer, env=dict(os.environ, YMPT_BIN=str(binary)), check=True)
