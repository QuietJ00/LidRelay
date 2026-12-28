"""Data-only figures. The runner stages approved references under fixed IDs."""
import math
import re
from functools import lru_cache
from itertools import groupby
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont, ImageOps

INK = "#192F45"
ACCENT = "#006C68"
WASH = "#F1F6F7"


@lru_cache(maxsize=32)
def font(size, bold):
    face = "Bold" if bold else "Regular"
    return ImageFont.truetype(str(Path(__file__).parent / "doc-fonts" / f"NanumGothic-{face}.ttf"), size)


FALLBACK = Path("/System/Library/Fonts/Supplemental/Arial Unicode.ttf")
# Joiners and presentation selectors have no shape of their own.
INVISIBLE = re.compile("[\u200b-\u200d\u2060\ufe0e\ufe0f\ufeff]")


@lru_cache(maxsize=2)
def glyphs(path):
    from reportlab.pdfbase.ttfonts import TTFontFile
    return frozenset(TTFontFile(str(path)).charToGlyph)


def spans(text):
    """Split text into (uses the fallback font, part). Never drop a character silently."""
    own = glyphs(Path(__file__).parent / "doc-fonts" / "NanumGothic-Regular.ttf")
    text = INVISIBLE.sub("", text)
    missing = {c for c in text if ord(c) not in own and c not in "\n\r\t"}
    if missing:
        other = glyphs(FALLBACK) if FALLBACK.is_file() else frozenset()
        lost = sorted(c for c in missing if ord(c) not in other)
        if lost:
            raise ValueError("이 문서에 표시할 수 없는 문자: " + " ".join(lost[:12]) + " · 다른 표현으로 바꾸세요.")
    return [(key, "".join(part)) for key, part in groupby(text, lambda c: c in missing)]


def number(value):
    """A short, readable value. 100/3 is 33.33 on a chart, not sixteen digits."""
    if isinstance(value, int):
        return str(value) if abs(value) < 10**15 else f"{value:.3e}"
    if value == 0:
        return "0"
    if 1 <= abs(value) < 1e15:
        return f"{value:.2f}".rstrip("0").rstrip(".")
    return f"{value:.3g}"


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
    if kind not in ("bar", "flow", "line", "timing", "paths", "fields") or not isinstance(labels, list) or not 2 <= len(labels) <= 7:
        raise ValueError("Expected 2–7 labels for diagram")
    canvas = Image.new("RGB", (1440, 900), WASH)
    draw = ImageDraw.Draw(canvas)

    def label(x, y, text, width, size=42, color=INK, anchor="lm", bold=False):
        if not isinstance(text, str) or not text.strip() or len(text) > 160 or not text.isprintable():
            raise ValueError("Invalid figure label")
        parts = spans(text)
        while size >= 26:
            face = font(size, bold)
            faces = [ImageFont.truetype(str(FALLBACK), size) if other else face for other, _ in parts]
            lengths = [draw.textlength(part, font=f) for f, (_, part) in zip(faces, parts)]
            if sum(lengths) <= width:
                if len(parts) == 1 and not parts[0][0]:
                    draw.text((x, y), parts[0][1], color, font=face, anchor=anchor)
                    return
                ascent, descent = face.getmetrics()
                left = x - sum(lengths) * {"l": 0, "m": .5, "r": 1}[anchor[0]]
                for f, (_, part), length in zip(faces, parts, lengths):
                    draw.text((left, y + (ascent-descent)/2), part, color, font=f, anchor="ls")
                    left += length
                return
            size -= 2
        raise ValueError("Shorten figure label: " + text[:24])

    label(64, 82, spec["title"], 1310, 50, bold=True)
    n = len(labels)
    if kind in ("timing", "paths"):
        rows = spec.get("rows")
        if not isinstance(rows, list) or len(rows) != n or not all(isinstance(row, list) for row in rows):
            raise ValueError("One diagram row per label required")
        if any(not isinstance(cell,str) for row in rows for cell in row):
            raise ValueError("Diagram cells must be strings")
        count = len(rows[0])
        timing = kind == "timing"
        if not 2 <= count <= (12 if timing else 4) or any(len(row) != count for row in rows):
            raise ValueError("Inconsistent diagram columns")
        dy = min(180, 640 / n)
        dx = 1000 / count
        start = 500 - dy * (n-1)/2
        if timing:
            for j in range(count):
                label(360+dx*(j+.5), start-dy*.5-20, str(j+1), dx-8, 30, anchor="mm")
        for i, row in enumerate(rows):
            y = start+i*dy
            label(56, y, labels[i], 280, 36, bold=True)
            for j, value in enumerate(row):
                if value == "" and timing:
                    continue
                x = 360+dx*j
                w = dx-(8 if timing else 60)
                h = min(106,dy-14)
                bg = "#DCEAEF" if timing else "#D6ECE7"
                if timing and value in ("EX","MEM"):
                    bg = "#B7E3D7" if value=="EX" else "#BBD9FC"
                draw.rectangle((x,y-h/2,x+w,y+h/2),fill=bg)
                label(x+w/2,y,value,w-12,34,anchor="mm",bold=True)
                if not timing and j+1<count:
                    right=x+dx-6
                    draw.line((x+w+4,y,right,y),fill=ACCENT,width=5)
                    draw.polygon([(right,y),(right-15,y-10),(right-15,y+10)],fill=ACCENT)
    elif kind == "fields":
        widths = spec.get("widths")
        if not isinstance(widths,list) or len(widths)!=n or not all(type(v) is int and 1<=v<=256 for v in widths):
            raise ValueError("Positive integer field widths required")
        x=62
        bit=sum(widths)
        for i,(name,bits) in enumerate(zip(labels,widths)):
            w=1316*bits/sum(widths)
            draw.rectangle((x,310,x+w-4,600),fill=("#DCEAEF","#B7E3D7","#BBD9FC")[i%3])
            label(x+w/2,411,name,w-14,40,anchor="mm",bold=True)
            label(x+w/2,514,f"{bit-1}:{bit-bits}",w-14,34,anchor="mm")
            bit-=bits
            x+=w
    elif kind == "flow":
        step = 690 / n
        radius=min(48, round(step*.37))
        for i, text in enumerate(labels):
            y = 148 + (i + .5) * step
            if i:
                draw.line((105, y-step+radius, 105, y-radius), ACCENT, 4)
            draw.ellipse((105-radius, y-radius, 105+radius, y+radius), ACCENT)
            label(105, y, str(i+1), 66, radius, "white", "mm", True)
            label(196, y, text, 1170, 59, bold=True)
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
                label(1370, y, number(value), 260, 38, anchor="rm", bold=True)
        else:
            points = [(130+i*1180/(n-1), 736-(v-lo)*500/span) for i,v in enumerate(values)]
            for y in (236, 486, 736):
                draw.line((130, y, 1310, y), "#CEDCDF", 2)
            draw.line(points, ACCENT, 8)
            for (x,y), text, value in zip(points,labels,values):
                draw.ellipse((x-13,y-13,x+13,y+13), ACCENT)
                label(x, y-47, number(value), min(230,1150/(n-1)), 34, anchor="mm", bold=True)
                label(x, 817, text, min(230,1150/(n-1)), 34, anchor="mm")
    canvas.save(target)
    return target
