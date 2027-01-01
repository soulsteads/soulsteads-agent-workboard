"""Prepare the reviewed GUI-only manifest/dispatch in a private staged checkout."""
from pathlib import Path
import shutil
import sys

root = Path(sys.argv[1])
manifest = root / "Cargo.toml"
text = manifest.read_text()
feature_marker = "workspace-preview = []"
target_marker = "[dev-dependencies]"
if text.count(feature_marker) != 1 or text.count(target_marker) != 1:
    raise SystemExit("Workboard manifest changed; review the GUI overlay and lock.")
text = text.replace(
    feature_marker, feature_marker + '\nnative-desktop = ["dep:soulsteads-platform-desktop-preview"]'
)
text = text.replace(
    target_marker,
    "[target.'cfg(target_os = \"linux\")'.dependencies]\n"
    'soulsteads-platform-desktop-preview = { path = "../platform/desktop", optional = true, features = ["product-app"] }\n\n'
    + target_marker,
)
manifest.write_text(text)
shutil.copyfile(root / "gui" / "Cargo.lock", root / "Cargo.lock")
shutil.copyfile(root / "gui" / "desktop_dispatch.rs", root / "src" / "desktop_dispatch.rs")
