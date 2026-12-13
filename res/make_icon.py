"""Draws the PC Pilot mark (a monitor with pilot wings, on the accent gradient) and writes the icon files.

    python make_icon.py <output folder>      (needs Pillow)

Writes icon.ico (16-256 px, PNG entries), icon-128.png (the window icon) and icon-32.png (the tray icon).
The same shapes are drawn by ui::mark in src/ui.rs; keep the two in step.
"""
import io, struct, sys
from PIL import Image, ImageChops, ImageDraw, ImageFilter

BIG = 1024
A, B, INK = (45, 168, 255), (34, 224, 208), (4, 16, 31)  # #2DA8FF -> #22E0D0, dark ink


def lerp(a, b, t):
    return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))


def gradient():
    row = Image.new("RGB", (BIG, 1))
    for x in range(BIG):
        row.putpixel((x, 0), lerp(A, B, x / (BIG - 1)))
    return row.resize((BIG, BIG))


def poly(mask, pts, fill=255):
    ImageDraw.Draw(mask).polygon([(x * BIG, y * BIG) for x, y in pts], fill=fill)


def rrect(mask, box, r, fill=255):
    ImageDraw.Draw(mask).rounded_rectangle([v * BIG for v in box], radius=r * BIG, fill=fill)


# wings are (root-top, tip, tip-bottom, root-bottom) quads on the left half; the right half is the mirror image
WINGS_FULL = [
    [(0.31, 0.335), (0.06, 0.255), (0.13, 0.335), (0.31, 0.405)],
    [(0.31, 0.43), (0.10, 0.375), (0.17, 0.445), (0.31, 0.50)],
    [(0.31, 0.52), (0.15, 0.495), (0.21, 0.555), (0.31, 0.585)],
]
WINGS_SMALL = [
    [(0.30, 0.33), (0.04, 0.24), (0.13, 0.36), (0.30, 0.44)],
    [(0.30, 0.47), (0.10, 0.42), (0.19, 0.54), (0.30, 0.59)],
]


def render(n):
    small = n <= 32
    body = Image.new("L", (BIG, BIG), 0)
    if small:
        rrect(body, (0.30, 0.28, 0.70, 0.64), 0.07)
        rrect(body, (0.44, 0.62, 0.56, 0.72), 0.0)
        rrect(body, (0.33, 0.70, 0.67, 0.78), 0.04)
        wings = WINGS_SMALL
    else:
        rrect(body, (0.31, 0.29, 0.69, 0.62), 0.06)
        rrect(body, (0.455, 0.60, 0.545, 0.71), 0.0)
        rrect(body, (0.36, 0.69, 0.64, 0.755), 0.03)
        wings = WINGS_FULL
    for w in wings:
        poly(body, w)
        poly(body, [(1 - x, y) for x, y in w])
    screen = Image.new("L", (BIG, BIG), 0)
    rrect(screen, (0.35, 0.33, 0.65, 0.585) if small else (0.355, 0.335, 0.645, 0.575), 0.035)
    body = ImageChops.subtract(body, screen)  # the screen shows the tile through the monitor
    if n >= 32:  # a heading arrow on the screen
        poly(body, [(0.50, 0.375), (0.575, 0.535), (0.50, 0.50), (0.425, 0.535)])
    tile = gradient()
    hl = Image.new("L", (BIG, BIG), 0)
    ImageDraw.Draw(hl).ellipse([-BIG * 0.2, -BIG * 0.9, BIG * 1.2, BIG * 0.45], fill=46)
    tile = Image.composite(Image.new("RGB", (BIG, BIG), (255, 255, 255)), tile, hl.filter(ImageFilter.GaussianBlur(BIG * 0.05)))
    out = Image.composite(Image.new("RGB", (BIG, BIG), INK), tile, body).convert("RGBA")
    m = Image.new("L", (BIG, BIG), 0)
    ImageDraw.Draw(m).rounded_rectangle([0, 0, BIG - 1, BIG - 1], radius=int(BIG * 0.26), fill=255)
    out.putalpha(m)
    return out.resize((n, n), Image.LANCZOS)


def png(im):
    b = io.BytesIO()
    im.save(b, "PNG")
    return b.getvalue()


def write_ico(path, sizes):
    blobs = [png(render(n)) for n in sizes]
    head = struct.pack("<HHH", 0, 1, len(sizes))
    off = 6 + 16 * len(sizes)
    entries = b""
    for n, blob in zip(sizes, blobs):
        entries += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(blob), off)
        off += len(blob)
    open(path, "wb").write(head + entries + b"".join(blobs))


if __name__ == "__main__":
    out = sys.argv[1] if len(sys.argv) > 1 else "."
    write_ico(f"{out}/icon.ico", [16, 20, 24, 32, 40, 48, 64, 128, 256])
    render(128).save(f"{out}/icon-128.png")
    render(32).save(f"{out}/icon-32.png")
    print("wrote", out)
