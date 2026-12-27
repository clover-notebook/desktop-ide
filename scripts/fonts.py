"""Makes the font files in crates/app/assets/fonts from the packages of Fontsource.

Fontsource splits each font into parts for web pages. The app needs one file for
each style, so this joins the parts, where the license allows it. Run it only to add or update a font:

    pip install fonttools==4.69.1 brotli==1.2.1
    python3 scripts/fonts.py
"""

import json
import subprocess
import sys
import tempfile
from pathlib import Path

from fontTools.merge import Merger
from fontTools.ttLib import TTFont, woff2

# The package, its version, the name of the font, and whether it has italics.
JOINED = [
    ("atkinson-hyperlegible-mono", "6.0.0", "Atkinson Hyperlegible Mono", True),
    ("fira-code", "6.0.0", "Fira Code", False),
    ("geist-mono", "6.0.1", "Geist Mono", True),
    ("maple-mono", "6.0.0", "Maple Mono", True),
    ("victor-mono", "6.0.1", "Victor Mono", True),
]
# The licenses of these reserve their names: a changed font may not use them. So
# their files are only unpacked. Of Cascadia Code only the Latin part has a file
# for each style, and other letters come from JetBrains Mono.
UNCHANGED = [
    ("@fontsource/cascadia-code", "6.0.1", "Cascadia Code", "LICENSE", {
        "Regular": "files/cascadia-code-latin-400-normal.woff2",
        "Italic": "files/cascadia-code-latin-400-italic.woff2",
        "Bold": "files/cascadia-code-latin-700-normal.woff2",
        "BoldItalic": "files/cascadia-code-latin-700-italic.woff2",
    }),
    ("@ibm/plex-mono", "2.5.0", "IBM Plex Mono", "LICENSE.txt", {
        style: f"fonts/complete/woff2/IBMPlexMono-{style}.woff2"
        for style in ["Regular", "Italic", "Bold", "BoldItalic"]
    }),
    ("source-code-pro", "2.42.0", "Source Code Pro", "LICENSE.md", {
        "Regular": "TTF/SourceCodePro-Regular.ttf",
        "Italic": "TTF/SourceCodePro-It.ttf",
        "Bold": "TTF/SourceCodePro-Bold.ttf",
        "BoldItalic": "TTF/SourceCodePro-BoldIt.ttf",
    }),
]
# The first has the ligatures. A part that a font lacks is left out.
PARTS = ["latin", "latin-ext", "greek", "cyrillic", "cyrillic-ext", "symbols2", "extra"]
STYLES = {
    ("400", "normal"): "Regular",
    ("400", "italic"): "Italic",
    ("700", "normal"): "Bold",
    ("700", "italic"): "BoldItalic",
}


def rename(font, family, style):
    """Fontsource keeps the names of the variable font in some packages."""
    words = {"BoldItalic": "Bold Italic"}.get(style, style)
    names = font["name"]
    file_name = f"{family.replace(' ', '')}-{style}"
    kept = [entry for entry in names.names if entry.nameID in (0, 5, 13, 14)]
    names.names = kept
    for name_id, text in [(1, family), (2, words), (3, file_name), (4, f"{family} {words}"), (6, file_name)]:
        names.setName(text, name_id, 3, 1, 0x409)
    bold, italic = "Bold" in style, "Italic" in style
    font["OS/2"].usWeightClass = 700 if bold else 400
    font["OS/2"].fsSelection = (font["OS/2"].fsSelection & 0x80) | (0x20 * bold) | (0x01 * italic)
    if not bold and not italic:
        font["OS/2"].fsSelection |= 0x40
    font["head"].macStyle = bold | (italic << 1)


def characters(path):
    with TTFont(path) as font:
        return set(font.getBestCmap())


def join(parts, target, family, style, work):
    """Leaves out parts that add no character."""
    files, known = [], set()
    for number, part in enumerate(parts):
        new = characters(part) - known
        if not new:
            continue
        known |= new
        font = TTFont(part)
        font.flavor = None
        plain = work / f"{number}.ttf"
        font.save(plain)
        files.append(str(plain))
    font = Merger().merge(files)
    rename(font, family, style)
    font.save(target)
    missing = known - characters(target)
    if missing:
        sys.exit(f"{target.name} lost {len(missing)} characters")
    print(f"{target.name}: {len(known)} characters, {target.stat().st_size // 1024} KB")


def download(package, version, work):
    packed = subprocess.run(
        ["npm", "pack", "--json", f"{package}@{version}"],
        cwd=work, check=True, capture_output=True, text=True,
    )
    archive = json.loads(packed.stdout)[0]["filename"]
    subprocess.run(["tar", "xzf", archive], cwd=work, check=True)
    return work / "package"


def copy_license(source, folder, family):
    text = source.read_text(encoding="utf-8").replace("\r\n", "\n")
    name = f"{family.replace(' ', '')}-OFL.txt"
    (folder / name).write_text(text.rstrip() + "\n", encoding="utf-8", newline="\n")


def main():
    folder = Path(__file__).parent.parent / "crates/app/assets/fonts"
    for name, version, family, has_italic in JOINED:
        with tempfile.TemporaryDirectory() as work:
            work = Path(work)
            package = download(f"@fontsource/{name}", version, work)
            copy_license(package / "LICENSE", folder, family)
            for (weight, slope), style in STYLES.items():
                if slope == "italic" and not has_italic:
                    continue
                parts = [package / f"files/{name}-{part}-{weight}-{slope}.woff2" for part in PARTS]
                parts = [part for part in parts if part.exists()]
                join(parts, folder / f"{family.replace(' ', '')}-{style}.ttf", family, style, work)
    for name, version, family, license, files in UNCHANGED:
        with tempfile.TemporaryDirectory() as work:
            package = download(name, version, Path(work))
            copy_license(package / license, folder, family)
            for style, file in files.items():
                target = folder / f"{family.replace(' ', '')}-{style}.ttf"
                if file.endswith(".ttf"):
                    target.write_bytes((package / file).read_bytes())
                else:
                    with open(target, "wb") as unpacked:
                        woff2.decompress(package / file, unpacked)
                print(f"{target.name}: {target.stat().st_size // 1024} KB")


main()
