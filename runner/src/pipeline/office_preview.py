"""Approximate slide pictures for review. Reads document.pptx, writes contact sheets.

No Office app is needed. Text wrapping, positions, fills, tables, pictures and simple
charts are drawn. Exact fonts, effects and chart styling are not. The caller runs this
without network access, because the deck may come from generated code.
"""
import json
import re
from functools import lru_cache
from io import BytesIO
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont
from pptx import Presentation
from pptx.oxml.ns import qn

WIDTH = 960
PER_SHEET = 4
MAX_SLIDES = 16
MAX_SHAPES = 1500
EMU = 12700
LABEL = re.compile(r'(?<![A-Za-z0-9])R[1-9][0-9]?(?![A-Za-z0-9²])')
Image.MAX_IMAGE_PIXELS = 40_000_000
FACE = '/System/Library/Fonts/AppleSDGothicNeo.ttc'
FALLBACK = '/System/Library/Fonts/Supplemental/Arial Unicode.ttf'
PALETTE = ['4472C4', 'ED7D31', 'A5A5A5', 'FFC000', '5B9BD5', '70AD47']


@lru_cache(maxsize=1)
def faces():
    found = {}
    for index in range(20):
        try:
            found.setdefault(ImageFont.truetype(FACE, 12, index=index).getname()[1], index)
        except OSError:
            break
    return found.get('Regular', 0), found.get('Bold', 0)


@lru_cache(maxsize=256)
def font(size, bold=False):
    return ImageFont.truetype(FACE, max(1, size), index=faces()[bool(bold)])


@lru_cache(maxsize=4096)
def missing(char):
    """The main face has no glyph, so it would draw an empty box that is not in the deck."""
    face = font(20)
    return not char.isspace() and bytes(face.getmask(char)) == bytes(face.getmask('\U0010ffff'))


@lru_cache(maxsize=256)
def fallback(size):
    try:
        return ImageFont.truetype(FALLBACK, max(1, size))
    except OSError:
        return None


def runs(text, size, bold):
    """[(text, font)] with a second face for characters that the main face lacks."""
    parts = []
    for char in text:
        face = (fallback(size) if missing(char) else None) or font(size, bold)
        if parts and parts[-1][1] is face:
            parts[-1][0] += char
        else:
            parts.append([char, face])
    return parts


def measure(text, size, bold=False):
    return sum(face.getlength(part) for part, face in runs(text, size, bold))


class Theme:
    def __init__(self, master):
        self.colors, self.map = {}, {}
        for rel in master.part.rels.values():
            if rel.reltype.endswith('/theme'):
                from lxml import etree
                parser = etree.XMLParser(resolve_entities=False, no_network=True)
                scheme = etree.fromstring(rel.target_part.blob, parser).find('.//' + qn('a:clrScheme'))
                for item in scheme if scheme is not None else ():
                    if len(item):
                        self.colors[etree.QName(item).localname] = item[0].get('lastClr') or item[0].get('val')
        mapping = master._element.find(qn('p:clrMap'))
        self.map = dict(mapping.attrib) if mapping is not None else {}

    def color(self, node, default=None):
        """The color of a fill or line element. Unknown kinds fall back to the default."""
        if node is None:
            return default
        for tag in ('a:srgbClr', 'a:schemeClr', 'a:sysClr'):
            found = node.find('.//' + qn(tag))
            if found is None:
                continue
            value = found.get('val')
            if tag == 'a:sysClr':
                value = found.get('lastClr')
            elif tag == 'a:schemeClr':
                value = self.colors.get(self.map.get(value, value))
            if not value or len(value) != 6:
                return default
            rgb = [int(value[i:i + 2], 16) for i in (0, 2, 4)]
            for change in found:
                amount = int(change.get('val', 0)) / 100000
                if change.tag == qn('a:lumMod'):
                    rgb = [c * amount for c in rgb]
                elif change.tag == qn('a:lumOff'):
                    rgb = [c + 255 * amount for c in rgb]
                elif change.tag == qn('a:alpha'):
                    rgb = [c * amount + 255 * (1 - amount) for c in rgb]
            return tuple(max(0, min(255, round(c))) for c in rgb)
        return default

    def fill(self, props, default=None):
        if props is None:
            return default
        for child in props:
            if child.tag == qn('a:noFill'):
                return None
            if child.tag in (qn('a:solidFill'), qn('a:gradFill'), qn('a:pattFill')):
                return self.color(child, default)
        return default


class Slide:
    def __init__(self, deck, slide, number):
        self.scale = WIDTH / deck.slide_width
        self.number, self.slide = number, slide
        self.theme = Theme(slide.slide_layout.slide_master)
        self.notes, self.simplified, self.count = [], set(), 0
        self.image = Image.new('RGB', (WIDTH, round(deck.slide_height * self.scale)), self.background())
        self.draw = ImageDraw.Draw(self.image)

    def background(self):
        for owner in (self.slide, self.slide.slide_layout, self.slide.slide_layout.slide_master):
            bg = owner._element.find('.//' + qn('p:bg'))
            if bg is not None:
                return self.theme.color(bg, (255, 255, 255))
        return (255, 255, 255)

    def run(self):
        for owner in (self.slide.slide_layout.slide_master, self.slide.slide_layout):
            for shape in owner.shapes:
                if not shape.is_placeholder:
                    self.shape(shape, (1, 0, 1, 0))
        for shape in self.slide.shapes:
            self.shape(shape, (1, 0, 1, 0))
        return self.image

    def box(self, shape, place):
        if None in (shape.left, shape.top, shape.width, shape.height):
            return None
        sx, dx, sy, dy = place
        return [v * self.scale for v in (shape.left * sx + dx, shape.top * sy + dy, shape.width * sx, shape.height * sy)]

    def shape(self, shape, place):
        self.count += 1
        if self.count > MAX_SHAPES:
            self.simplified.add('shapes beyond the limit')
            return
        box = self.box(shape, place)
        if box is None:
            return
        x, y, w, h = box
        kind = shape._element.tag
        if kind == qn('p:grpSp'):
            frame = shape._element.grpSpPr.find(qn('a:xfrm'))
            off, ext = (frame.find(qn(t)) if frame is not None else None for t in ('a:chOff', 'a:chExt'))
            if off is not None and ext is not None and int(ext.get('cx')) and int(ext.get('cy')):
                sx, sy = shape.width * place[0] / int(ext.get('cx')), shape.height * place[2] / int(ext.get('cy'))
                place = (sx, shape.left * place[0] + place[1] - int(off.get('x')) * sx,
                         sy, shape.top * place[2] + place[3] - int(off.get('y')) * sy)
            for child in shape.shapes:
                self.shape(child, place)
        elif kind == qn('p:pic'):
            self.picture(shape, x, y, w, h)
        elif getattr(shape, 'has_table', False) and shape.has_table:
            self.table(shape.table, x, y)
        elif getattr(shape, 'has_chart', False) and shape.has_chart:
            self.chart(shape.chart, x, y, w, h)
        elif kind == qn('p:cxnSp'):
            self.line(shape, x, y, w, h)
        elif kind == qn('p:sp'):
            self.auto(shape, x, y, w, h)
            if shape.has_text_frame and shape.text_frame.text.strip():
                self.text(shape, x, y, w, h)
        else:
            self.outline(x, y, w, h, 'object')

    def outline(self, x, y, w, h, label):
        self.simplified.add(label)
        self.draw.rectangle((x, y, x + w, y + h), outline=(150, 150, 150))
        self.draw.text((x + 4, y + 4), f'[{label}]', font=font(12), fill=(110, 110, 110))

    def stroke(self, shape):
        ln = shape._element.spPr.find(qn('a:ln')) if shape._element.spPr is not None else None
        color = self.theme.fill(ln)
        width = int(ln.get('w', 9525)) if ln is not None else 9525
        return color, max(1, round(width * self.scale))

    def line(self, shape, x, y, w, h):
        color, width = self.stroke(shape)
        frame = shape._element.spPr.find(qn('a:xfrm'))
        x1, x2 = (x + w, x) if frame is not None and frame.get('flipH') == '1' else (x, x + w)
        y1, y2 = (y + h, y) if frame is not None and frame.get('flipV') == '1' else (y, y + h)
        self.draw.line((x1, y1, x2, y2), fill=color or (90, 90, 90), width=width)

    def auto(self, shape, x, y, w, h):
        props = shape._element.spPr
        style = shape._element.find(qn('p:style'))
        fill = self.theme.fill(props, self.theme.color(style.find(qn('a:fillRef'))) if style is not None else None)
        line, width = self.stroke(shape)
        if fill is None and line is None:
            return
        preset = props.find(qn('a:prstGeom'))
        name = preset.get('prst') if preset is not None else ''
        area = (x, y, x + max(w, 1), y + max(h, 1))
        custom = props.find(qn('a:custGeom'))
        if custom is not None:
            for path in custom.iter(qn('a:path')):
                pw, ph = int(path.get('w', 0)) or 1, int(path.get('h', 0)) or 1
                points = [(x + int(p.get('x')) * w / pw, y + int(p.get('y')) * h / ph)
                          for p in path.iter(qn('a:pt')) if p.get('x').lstrip('-').isdigit() and p.get('y').lstrip('-').isdigit()]
                if len(points) > 1:
                    if fill and path.find(qn('a:close')) is not None:
                        self.draw.polygon(points, fill=fill)
                    self.draw.line(points, fill=line or fill, width=width)
        elif name == 'ellipse':
            self.draw.ellipse(area, fill=fill, outline=line, width=width)
        elif name.startswith('round'):
            self.draw.rounded_rectangle(area, radius=min(w, h) / 8, fill=fill, outline=line, width=width)
        elif name == 'line':
            self.draw.line((x, y, x + w, y + h), fill=line or fill, width=width)
        else:
            if name not in ('rect', ''):
                self.simplified.add('decorative shapes')
            self.draw.rectangle(area, fill=fill, outline=line, width=width)

    def inherited(self, shape):
        """Size, bold, color and alignment that a placeholder takes from its layout or master."""
        result = {}
        owners = []
        if shape.is_placeholder:
            layout = self.slide.slide_layout
            wanted = shape.placeholder_format
            for owner in (layout.slide_master, layout):
                for other in owner.placeholders:
                    fmt = other.placeholder_format
                    if fmt.idx == wanted.idx or fmt.type == wanted.type:
                        owners.append(other._element)
                        break
            styles = layout.slide_master._element.find(qn('p:txStyles'))
            if styles is not None:
                title = 'TITLE' in str(wanted.type)
                owners.insert(0, styles.find(qn('p:titleStyle' if title else 'p:bodyStyle')))
        for owner in owners + [shape._element]:
            level = owner.find('.//' + qn('a:lvl1pPr')) if owner is not None else None
            if level is None:
                continue
            if level.get('algn'):
                result['align'] = level.get('algn')
            props = level.find(qn('a:defRPr'))
            if props is not None:
                if props.get('sz'):
                    result['size'] = int(props.get('sz')) / 100
                if props.get('b'):
                    result['bold'] = props.get('b') == '1'
                result['color'] = self.theme.color(props.find(qn('a:solidFill')), result.get('color'))
        return result

    def paragraphs(self, frame, base):
        """[(alignment, spacing, [(text, size px, bold, color)])]"""
        fit = frame._txBody.find('.//' + qn('a:normAutofit'))
        shrink = int(fit.get('fontScale', 100000)) / 100000 if fit is not None else 1
        black = self.theme.color(None, (0, 0, 0))
        for para in frame.paragraphs:
            props = para._p.find(qn('a:pPr'))
            align = (props.get('algn') if props is not None else None) or base.get('align', 'l')
            spacing = para.line_spacing if isinstance(para.line_spacing, float) else 1.0
            gap = sum(v.pt if v is not None and hasattr(v, 'pt') else 0 for v in (para.space_before, para.space_after))
            pieces = []
            for node in para._p:
                if node.tag == qn('a:br'):
                    pieces.append(('\n', None, False, black))
                    continue
                if node.tag not in (qn('a:r'), qn('a:fld')):
                    continue
                run = node.find(qn('a:rPr'))
                default = props.find(qn('a:defRPr')) if props is not None else None
                size = next((int(p.get('sz')) / 100 for p in (run, default) if p is not None and p.get('sz')), base.get('size', 18))
                bold = next((p.get('b') == '1' for p in (run, default) if p is not None and p.get('b')), base.get('bold', False))
                color = next((c for c in (self.theme.color(p.find(qn('a:solidFill'))) for p in (run, default) if p is not None) if c), None)
                value = ''.join(t.text or '' for t in node.iter(qn('a:t')))
                pieces.append((value, max(1, round(size * shrink * EMU * self.scale)), bold, color or base.get('color') or black))
            yield align, spacing, gap * EMU * self.scale, pieces

    @staticmethod
    def wrap(pieces, width, enabled):
        """Break at spaces. A word wider than the box is broken inside."""
        lines, line, used = [], [], 0
        def flush():
            nonlocal line, used
            lines.append(line)
            line, used = [], 0
        for value, size, bold, color in pieces:
            for n, part in enumerate(value.replace('\v', '\n').split('\n')):
                if n:
                    flush()
                if size is None:
                    continue
                words = part.split(' ')
                for i, word in enumerate(words):
                    token = word + (' ' if i < len(words) - 1 else '')
                    length = measure(token, size, bold)
                    if enabled and line and used + measure(word, size, bold) > width:
                        flush()
                    if enabled and length > width > 0:
                        for char in token:
                            step = measure(char, size, bold)
                            if line and used + step > width:
                                flush()
                            line.append((char, size, bold, color))
                            used += step
                    elif token:
                        line.append((token, size, bold, color))
                        used += length
        flush()
        return lines

    def text(self, shape, x, y, w, h, frame=None, base=None, cell=False):
        frame = frame or shape.text_frame
        base = base if base is not None else self.inherited(shape)
        body = frame._txBody.find(qn('a:bodyPr'))
        inset = [int(body.get(k, d)) * self.scale if body is not None else d * self.scale
                 for k, d in (('lIns', 91440), ('tIns', 45720), ('rIns', 91440), ('bIns', 45720))]
        wraps = body is None or body.get('wrap') != 'none'
        room = w - inset[0] - inset[2]
        rows, total = [], 0
        for align, spacing, gap, pieces in self.paragraphs(frame, base):
            for line in self.wrap(pieces, room + 1, wraps):
                size = max((p[1] for p in line), default=max((p[1] or 0 for p in pieces), default=0) or 12)
                rows.append((align, line, size * 1.2 * spacing))
                total += size * 1.2 * spacing
            total += gap
            rows.append((align, None, gap))
        anchor = (body.get('anchor') if body is not None else None) or ('ctr' if cell else 't')
        space = h - inset[1] - inset[3]
        # The saved size of a self-sizing box is a guess by the program that wrote the file.
        fits = body is not None and body.find(qn('a:spAutoFit')) is not None
        label = ' '.join(frame.text.split())[:40]
        if not cell and total > space * (1.5 if fits else 1.1) + 4:
            self.notes.append(f'slide {self.number}: text may not fit its box: {label}')
        top = y + inset[1] + (max(0, space - total) / 2 if anchor == 'ctr' else space - total if anchor == 'b' else 0)
        for align, line, height in rows:
            if line:
                length = sum(measure(t, s, b) for t, s, b, _ in line)
                left = x + inset[0] + ((room - length) / 2 if align == 'ctr' else room - length if align == 'r' else 0)
                if left + length > WIDTH + 2 or left < -2:
                    self.notes.append(f'slide {self.number}: text leaves the slide: {label}')
                for value, size, bold, color in line:
                    for part, face in runs(value, size, bold):
                        self.draw.text((left, top + height * 0.8), part, font=face, fill=color, anchor='ls')
                        left += face.getlength(part)
            top += height
        if top - (0 if anchor == 'b' else inset[3]) > self.image.height + 4:
            self.notes.append(f'slide {self.number}: text leaves the slide: {label}')
        return total

    def table(self, table, x, y):
        header = table._tbl.tblPr is not None and table._tbl.tblPr.get('firstRow') == '1'
        for number, row in enumerate(table.rows):
            height, left = row.height * self.scale, x
            for cell, column in zip(row.cells, table.columns):
                width = column.width * self.scale
                props = cell._tc.find(qn('a:tcPr'))
                first = header and number == 0
                fill = self.theme.fill(props, self.theme.color(None, (68, 114, 196)) if first else (255, 255, 255))
                self.draw.rectangle((left, y, left + width, y + height), fill=fill, outline=(170, 170, 170))
                if cell.text.strip():
                    dark = fill is not None and sum(fill) < 330
                    self.text(None, left, y, width, height, cell.text_frame,
                              {'color': (255, 255, 255) if dark else (0, 0, 0)}, True)
                left += width
            y += height

    def picture(self, shape, x, y, w, h):
        try:
            with Image.open(BytesIO(shape.image.blob)) as source:
                image = source.convert('RGBA')
            iw, ih = image.size
            image = image.crop((round(iw * shape.crop_left), round(ih * shape.crop_top),
                                round(iw * (1 - shape.crop_right)), round(ih * (1 - shape.crop_bottom))))
            image = image.resize((max(1, min(4000, round(w))), max(1, min(4000, round(h)))))
            self.image.paste(image, (round(x), round(y)), image)
        except Exception:
            self.outline(x, y, w, h, 'picture')

    def chart(self, chart, x, y, w, h):
        """Series and labels only. Axis styling is simplified."""
        plot = chart.plots[0]
        kind = plot._element.tag.rsplit('}', 1)[-1]
        names = [str(c) for c in plot.categories]
        series = [(s.name, [v if isinstance(v, (int, float)) else 0 for v in s.values][:60], s) for s in list(plot.series)[:8]]
        self.simplified.add('charts')
        if kind not in ('barChart', 'lineChart') or not names or not series:
            return self.outline(x, y, w, h, 'chart ' + kind)
        horizontal = kind == 'barChart' and plot._element.find(qn('c:barDir')).get('val') == 'bar'
        values = [v for _, row, _ in series for v in row]
        low, high = min(0, *values), max(0, *values)
        span = (high - low) or 1
        face = font(12)
        color = [self.theme.color(s._element.find(qn('c:spPr')), tuple(int(PALETTE[i % 6][k:k + 2], 16) for k in (0, 2, 4)))
                 for i, (_, _, s) in enumerate(series)]
        written = [{int(d.find(qn('c:idx')).get('val')): ''.join(t.text or '' for t in d.iter(qn('a:t')))
                    for d in s._element.iter(qn('c:dLbl')) if d.find(qn('c:idx')) is not None} for _, _, s in series]
        top = y + 8
        if len(series) > 1:
            left = x + 8
            for (name, _, _), tone in zip(series, color):
                self.draw.rectangle((left, top + 2, left + 9, top + 11), fill=tone)
                self.draw.text((left + 13, top), str(name), font=face, fill=(70, 70, 70))
                left += 26 + face.getlength(str(name))
            top += 20
        side = max((face.getlength(n) for n in names), default=0) + 10 if horizontal else 8
        area = (x + side, top + 14, x + w - (40 if horizontal else 8), y + h - (8 if horizontal else 22))
        across, tall = area[2] - area[0], area[3] - area[1]
        if across < 20 or tall < 20:
            return self.outline(x, y, w, h, 'chart')
        slot = (tall if horizontal else across) / len(names)
        codes = [n.get('formatCode', '') for n in chart._chartSpace.iter(qn('c:numFmt'))]
        percent = any('%' in code for code in codes)
        special = [{int(p.find(qn('c:idx')).get('val')): self.theme.color(p.find(qn('c:spPr')))
                    for p in s._element.iter(qn('c:dPt')) if p.find(qn('c:idx')) is not None} for _, _, s in series]
        number = lambda v: f'{v:.1%}' if percent else f'{v:,.2f}'.rstrip('0').rstrip('.')
        at = lambda v: (v - low) / span
        for i, name in enumerate(names):
            middle = (area[1] if horizontal else area[0]) + slot * (i + .5)
            if horizontal:
                self.draw.text((area[0] - 5, middle), name, font=face, fill=(70, 70, 70), anchor='rm')
            else:
                self.draw.text((middle, area[3] + 4), name, font=face, fill=(70, 70, 70), anchor='mt')
        for n, (_, row, _) in enumerate(series):
            points = []
            for i, value in enumerate(row[:len(names)]):
                label = written[n].get(i) or number(value)
                tone = special[n].get(i) or color[n]
                thick = slot * .7 / (1 if kind == 'lineChart' else len(series))
                start = (area[1] if horizontal else area[0]) + slot * (i + .15) + (0 if kind == 'lineChart' else thick * n)
                if horizontal:
                    ends = sorted((area[0] + across * at(0), area[0] + across * at(value)))
                    self.draw.rectangle((ends[0], start, ends[1], start + thick), fill=tone)
                    self.draw.text((ends[1] + 4, start + thick / 2), label, font=face, fill=(50, 50, 50), anchor='lm')
                    continue
                height = area[3] - tall * at(value)
                if kind == 'lineChart':
                    points.append((start + thick / 2, height))
                else:
                    ends = sorted((area[3] - tall * at(0), height))
                    self.draw.rectangle((start, ends[0], start + thick, ends[1]), fill=tone)
                self.draw.text((start + thick / 2, height - 4), label, font=face, fill=(50, 50, 50), anchor='mb')
            if len(points) > 1:
                self.draw.line(points, fill=color[n], width=3)
        self.draw.line((area[0], area[3], area[2], area[3]) if not horizontal else (area[0], area[1], area[0], area[3]), fill=(150, 150, 150))


def words(shapes):
    for shape in shapes:
        if shape._element.tag == qn('p:grpSp'):
            yield from words(shape.shapes)
        elif getattr(shape, 'has_table', False) and shape.has_table:
            yield from (cell.text for row in shape.table.rows for cell in row.cells)
        elif getattr(shape, 'has_text_frame', False) and shape.has_text_frame:
            yield shape.text_frame.text


def main():
    deck = Presentation('document.pptx')
    slides = list(deck.slides)
    sheets, notes, simplified, failed = [], [], set(), []
    shown = range(1, min(len(slides), MAX_SLIDES) + 1)
    for start in range(0, len(shown), PER_SHEET):
        numbers = list(shown)[start:start + PER_SHEET]
        images = []
        for number in numbers:
            try:
                page = Slide(deck, slides[number - 1], number)
            except Exception:
                failed.append(number)
                continue
            try:
                images.append((number, page.run()))
            except Exception:
                # One unusual slide must not hide the others.
                failed.append(number)
            notes += page.notes
            simplified |= page.simplified
        if not images:
            continue
        width, height = images[0][1].size
        columns = 1 if len(images) == 1 else 2
        sheet = Image.new('RGB', (columns * (width + 6), (len(images) + columns - 1) // columns * (height + 6)), '#808080')
        for n, (_, image) in enumerate(images):
            sheet.paste(image, (n % columns * (width + 6), n // columns * (height + 6)))
        name = f'sheet-{len(sheets) + 1}.png'
        sheet.save(name)
        sheets.append({'file': name, 'slides': [n for n, _ in images]})
    for number, slide in enumerate(slides, 1):
        labels = sorted({m for text in words(slide.shapes) for m in LABEL.findall(text)})
        if labels:
            notes.append(f"slide {number}: shows {', '.join(labels)}. If these are attachment IDs, name the source instead")
    print(json.dumps({'slides': len(slides), 'sheets': sheets, 'notes': list(dict.fromkeys(notes))[:12],
                      'simplified': sorted(simplified), 'failed': failed}, ensure_ascii=False))


if __name__ == '__main__':
    main()
