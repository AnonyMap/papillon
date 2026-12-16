"""Build our tiny component fixture without committing a binary ZIP."""
from pathlib import Path
import io, zipfile

def stars():
    root = Path(__file__).with_name("stars")
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as archive:
        for path in root.rglob("*"):
            if path.is_file():
                archive.write(path, path.relative_to(root))
    return buf.getvalue()
