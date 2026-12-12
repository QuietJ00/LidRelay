"""Data-only figures. The runner stages approved references under fixed IDs."""
import math
import re
from functools import lru_cache
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont, ImageOps

INK = "#192F45"
ACCENT = "#006C68"


@lru_cache(maxsize=32)
def font(size, bold):
    face = "Bold" if bold else "Regular"
    return ImageFont.truetype(str(Path(__file__).parent / "doc-fonts" / f"NanumGothic-{face}.ttf"), size)


def figure(spec, index):
    kind = spec["kind"]
    target = Path(f"figure-{index}.png")
    if kind == "image":
        key = spec["id"]
        if not re.fullmatch(r"V[1-9][0-9]*", key):
            raise ValueError("Use an existing visual ID")
        with Image.open(key + ".jpg") as original:
            if original.width * original.height > 40000000:
                raise ValueError("Reference too large")
            image = ImageOps.exif_transpose(original).convert("RGB")
            image.thumbnail((1800, 1800))
            image.save(target)
        return target
    labels = spec["labels"]
    if kind not in ("bar", "flow", "line") or not isinstance(labels, list) or not 2 <= len(labels) <= 7:
        raise ValueError("Expected 2–7 labels for bar, line or flow")
    canvas = Image.new("RGB", (1440, 900), "#F1F6F7")
    draw = ImageDraw.Draw(canvas)

    def label(x, y, text, width, size=42, color=INK, anchor="lm", bold=False):
        if not isinstance(text, str) or not text.strip() or len(text) > 160 or not text.isprintable():
            raise ValueError("Invalid figure label")
        while size >= 26:
            face = font(size, bold)
            if draw.textlength(text, font=face) <= width:
                draw.text((x, y), text, color, font=face, anchor=anchor)
                return
            size -= 2
        raise ValueError("Shorten figure label: " + text[:24])

    label(64, 82, spec["title"], 1310, 50, bold=True)
    n = len(labels)
    if kind == "flow":
        step = 690 / n
        for i, text in enumerate(labels):
            y = 148 + (i + .5) * step
            if i:
                draw.line((105, y-step, 105, y), "#80B9B4", 5)
            draw.ellipse((69, y-36, 141, y+36), ACCENT)
            label(105, y, str(i+1), 60, 36, "white", "mm", True)
            label(180, y, text, 1190)
    else:
        values = spec["values"]
        if not isinstance(values, list) or len(values) != n or not all(
            type(v) in (int, float) and math.isfinite(v) and abs(v) <= 1e100 for v in values
        ):
            raise ValueError("Provide one finite numeric value per label")
        lo, hi = min(0, min(values)), max(0, max(values))
        span = hi-lo or 1
        if kind == "bar":
            zero = 394 - 688*lo/span
            draw.line((zero, 155, zero, 840), "#90A3AB", 3)
            for i, (text, value) in enumerate(zip(labels, values)):
                y = 150 + (i+.5)*690/n
                end = zero + 688*value/span
                label(64, y, text, 305, 38)
                if value:
                    draw.rectangle((min(zero,end), y-23, max(zero,end), y+23), ACCENT)
                label(1370, y, str(value), 260, 38, anchor="rm", bold=True)
        else:
            points = [(130+i*1180/(n-1), 736-(v-lo)*500/span) for i,v in enumerate(values)]
            for y in (236, 486, 736):
                draw.line((130, y, 1310, y), "#CEDCDF", 2)
            draw.line(points, ACCENT, 8)
            for (x,y), text, value in zip(points,labels,values):
                draw.ellipse((x-13,y-13,x+13,y+13), ACCENT)
                label(x, y-47, str(value), min(230,1150/(n-1)), 34, anchor="mm", bold=True)
                label(x, 817, text, min(230,1150/(n-1)), 34, anchor="mm")
    canvas.save(target)
    return target
