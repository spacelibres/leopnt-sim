"""Prepare the browser index and visualization vertices from the official NGA grid."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import struct

from PIL import Image

SOURCE = "https://cdn.proj.org/us_nga_egm08_25.tif"
SHA256 = "4191d471eefebf24091b56dbc604353cb3b8cf8cc70e448bb9ae56a272bef17a"


def prepare(path, output):
    with path.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != SHA256:
            raise ValueError("Input does not match the PROJ-data catalogue SHA-256")
    output.mkdir(parents=True, exist_ok=True)
    with Image.open(path) as image, path.open("rb") as stream:
        tags = image.tag_v2
        if (image.size != (8640, 4321) or tags[259] != 8 or tags[317] != 3
                or tags[322] != 256 or tags[323] != 256):
            raise ValueError("Unsupported GeoTIFF layout")
        tiles = []
        for offset, size in zip(tags[324], tags[325], strict=True):
            stream.seek(offset)
            tiles.append([offset, size, hashlib.sha256(stream.read(size)).hexdigest()])
        vertices = b"".join(struct.pack("<f", image.getpixel((x, y)))
                            for y in range(0, 4321, 48) for x in range(0, 8640, 48))
    destination = output / "us_nga_egm08_25.tif"
    if path.resolve() != destination.resolve():
        shutil.copyfile(path, destination)
    (output / "surface.f32le").write_bytes(vertices)
    manifest = {
        "model": "EGM2008", "source": SOURCE, "sha256": SHA256,
        "license": "Public domain, derived from work by NGA (GeoTIFF tag 33432)",
        "frame": "WGS 84 (EPSG:4979) to EGM2008 height (EPSG:3855)",
        "unit": "metre", "tide_system": "tide_free",
        "grid": "PixelIsPoint, node (0,0) at 90 N / 180 W, 2.5 arc-minute spacing",
        "size": path.stat().st_size, "tiles": tiles,
        "surface": {"step_deg": 2, "sha256": hashlib.sha256(vertices).hexdigest(),
                    "source_stride_nodes": 48, "encoding": "little-endian float32"},
    }
    (output / "index.json").write_text(json.dumps(manifest, separators=(",", ":")) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("grid", type=Path)
    parser.add_argument("output", type=Path)
    options = parser.parse_args()
    prepare(options.grid, options.output)
