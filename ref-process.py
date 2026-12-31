"""Private reference extraction on the 실행 Mac."""
import tempfile, atexit, codecs, lzma, zlib
import pypdfium2 as pdf
import struct
from xlrd.biffh import XLRDError
from openpyxl.utils.exceptions import InvalidFileException
import argparse, base64, hashlib, io, json, os, re, stat, subprocess, sys, tarfile, zipfile, gzip, warnings, unicodedata
from pathlib import Path, PurePosixPath
sys.path.insert(0, str(Path(__file__).resolve().parent))
from studio_library import zip_name
from defusedxml import ElementTree as ET
from html.parser import HTMLParser
from PIL import Image, ImageOps
import pillow_heif

pillow_heif.register_heif_opener()
# Current phones take 48 to 100 megapixel photos. Images are reduced right after decoding.
Image.MAX_IMAGE_PIXELS = 120000000
warnings.simplefilter("error", Image.DecompressionBombWarning)
os.umask(0o077)
Mi = 1024**2
bad = re.compile(
    r"(^|/)(\.[^/]*|node_modules|vendor|dist|build|target|__pycache__|coverage|id_(rsa|dsa|ecdsa|ed25519).*|.*(?:secret|credential|password|private[-_]?key|api[-_]?key|token|cookie|keychain).*|.*\.(?:pem|p12|pfx|key|keystore|kdbx|mobileprovision|env|sqlite|db))(/|$)",
    re.I,
)
secret = re.compile(
    r'-----BEGIN [ A-Z]*PRIVATE KEY|(?:(?:(?<![A-Za-z0-9])sk-|(?:\\[nrt]|\\u[0-9a-fA-F]{4}|%[0-9a-fA-F]{2})sk-|sk-(?:proj-|ant-))|gh[pousr]_|github_pat_|AIza|xox[baprs]-)[\w-]{18,}|(?:password|passwd|api[-_]?key|access[-_]?token|client[-_]?secret)["\x27 ]*[:=]\s*["\x27]?[^\s"\x27]{5,}|Bearer\s+[\w.=-]{10,}|://[^/\s:]+:[^/\s]+@|\b\d{6}-[1-4]\d{6}\b',
    re.I,
)


# Repository settings carry no credentials. Unlisted hidden files stay protected.
HARMLESS = {".gitignore", ".gitattributes", ".gitkeep", ".editorconfig", ".prettierrc", ".eslintrc", ".eslintrc.json",
            ".nvmrc", ".nojekyll", ".dockerignore", ".python-version", ".swift-version", ".ruby-version"}


def check(ok, msg):
    if not ok:
        raise ValueError(msg)


def safe(n):
    return (
        n
        and not n.startswith("/")
        and not re.search(r"[\\\x00-\x1f\x7f]", n)
        and not bad.search(n)
        and ".." not in PurePosixPath(n).parts
        and not secret.search(n)
    )


def display_name(name):
    return "".join(c if c.isprintable() else "?" for c in name)[-100:]


def sha(b):
    return hashlib.sha256(b).hexdigest()


def natural(n):
    return [int(x) if x.isdigit() else x for x in re.split(r"(\d+)", n)]


def xml(b):
    return ET.fromstring(b, forbid_dtd=True)


def tag(e):
    return e.tag.split("}")[-1]


def flatten(root):
    return "\n".join(
        "".join(
            (v.text or "")
            if tag(v) == "t"
            else "\t"
            if tag(v) == "tab"
            else "\n"
            if tag(v) == "br"
            else ""
            for v in p.iter()
        )
        for p in root.iter()
        if tag(p) in ("p", "paragraph")
    )


class Prose(HTMLParser):
    """Text of an EPUB page. Its document type and entities are normal there, so XML rules do not fit."""

    HIDDEN = {"head", "script", "style"}
    BLOCKS = {"p", "div", "br", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6", "section", "blockquote", "pre"}

    def __init__(self):
        super().__init__()
        self.parts, self.hidden = [], None

    def handle_starttag(self, name, attrs):
        if self.hidden == "head" and name == "body":
            self.hidden = None
        if self.hidden is None and name in self.HIDDEN:
            self.hidden = name
        elif name in self.BLOCKS:
            self.parts.append("\n")

    def handle_startendtag(self, name, attrs):
        # <title/> or <script/> has no content that could be hidden.
        if name in self.BLOCKS:
            self.parts.append("\n")

    def handle_endtag(self, name):
        if name == self.hidden:
            self.hidden = None
        elif name in ("td", "th"):
            self.parts.append("\t")

    def handle_data(self, text):
        if self.hidden is None:
            self.parts.append(re.sub(r"\s+", " ", text))


def prose(data):
    for encoding in ("utf-16",) if data[:2] in (b"\xff\xfe", b"\xfe\xff") else ("utf-8-sig", "cp949"):
        try:
            page = Prose()
            page.feed(data.decode(encoding))
            page.close()
            return re.sub(r" *\n\s*", "\n", "".join(page.parts)).strip()
        except UnicodeDecodeError:
            continue
    raise MalformedDocument()


def side_parts(archive, names):
    """Text beside the main text of an Office file: comments, SmartArt and the data of charts."""
    owners = {}
    for name in names:
        found = re.fullmatch(r"xl/worksheets/_rels/(sheet\d+)\.xml\.rels", name)
        if found:
            for link in xml(archive.read(name)).iter():
                target = link.get("Target") or ""
                owners[target.rsplit("/", 1)[-1]] = found[1]
    for name in names:
        if re.fullmatch(r"xl/(?:comments/)?comments?\d*\.xml", name):
            sheet = owners.get(name.rsplit("/", 1)[-1], "")
            for note in xml(archive.read(name)).iter():
                if note.tag.endswith("}comment"):
                    text = " ".join("".join(note.itertext()).split())
                    yield f"comments {sheet}".strip(), f"{note.get('ref')}: {text}"
        elif re.fullmatch(r"word/comments\.xml|ppt/comments/[^/]+\.xml|(?:word|ppt|xl)/diagrams/data\d+\.xml", name):
            root = xml(archive.read(name))
            lines = [" ".join("".join(p.itertext()).split()) for p in root.iter() if p.tag.endswith(("}p", "}text"))]
            yield name, "\n".join(line for line in lines if line)
        elif re.fullmatch(r"(?:word|ppt|xl)/charts/chart\d+\.xml", name):
            values = [v.text for v in xml(archive.read(name)).iter() if v.tag.endswith(("}v", "}t")) and v.text]
            yield "chart data " + name, " | ".join(values)


def beside_slides(path):
    """What an editor of slide texts does not list: speaker notes, comments, SmartArt, chart data."""
    parts, seen = [], set()
    with zipfile.ZipFile(path) as z:
        names = sorted(z.namelist(), key=lambda n: [int(x) if x.isdigit() else x for x in re.split(r"(\d+)", n)])
        for n in names:
            if re.fullmatch(r"ppt/slides/slide\d+\.xml", n):
                parts.append(("speaker notes for " + n, speaker_notes(z, n, seen)))
        parts += side_parts(z, names)
    return "".join(f"\n[{place}]\n{text}" for place, text in parts if text.strip())


def speaker_notes(archive, slide, seen):
    # Relationship IDs, slide parts and notes part numbers need not coincide.
    rels = "ppt/slides/_rels/" + slide.split("/")[-1] + ".rels"
    if rels not in archive.NameToInfo:
        return ""
    for rel in xml(archive.read(rels)):
        if not rel.get("Type", "").endswith("/notesSlide") or rel.get("TargetMode") == "External":
            continue
        match = re.fullmatch(r"(?:\.\./|/ppt/)(notesSlides/notesSlide\d+\.xml)", rel.get("Target", ""))
        if not match:
            continue
        name = "ppt/" + match[1]
        if name in seen or name not in archive.NameToInfo:
            continue
        seen.add(name)
        root = xml(archive.read(name))
        bodies = []
        for shape in root.iter():
            if tag(shape) != "sp":
                continue
            role = next((v.get("type") for v in shape.iter() if tag(v) == "ph"), None)
            if role in ("body", None):
                bodies.append(flatten(shape))
        return "\n".join(bodies).strip()
    return ""


def text_encoding(stream, ext):
    """Decide before copying, so a large cp949 table is stored once and correctly."""
    head = stream.read(4)
    names = ["utf-16"] if head[:2] in (b"\xff\xfe", b"\xfe\xff") else ["utf-8-sig"]
    if ext in (".txt", ".csv", ".tsv", ".md"):
        names.append("cp949")
    for name in names:
        stream.seek(0)
        decoder = codecs.getincrementaldecoder(name)()
        try:
            while block := stream.read(Mi):
                decoder.decode(block)
            decoder.decode(b"", final=True)
            return name
        except UnicodeDecodeError:
            continue
    return None


def pages(spec, count):
    if not spec:
        return list(range(1, count + 1))
    nums = []
    for item in spec.split(","):
        check(re.fullmatch(r"\d+(-\d+)?", item), "페이지 예시 1-3,5")
        v = list(map(int, item.split("-")))
        check(1 <= v[0] <= v[-1] <= count, "PDF 페이지 범위 오류")
        nums.extend(range(v[0], v[-1] + 1))
        check(len(nums) <= 100000, "지정한 범위가 너무 큽니다")
    return sorted(set(nums))


MAX_VISUALS = 512
MAX_VISUAL_BYTES = 31 * Mi


class MalformedDocument(Exception):
    pass


class Packet:
    def __init__(self):
        self.spool=tempfile.TemporaryDirectory(dir=Path(__file__).resolve().parent,prefix="extract-")
        atexit.register(self.spool.cleanup)
        self.items = []
        self.skip = []
        self.blocked = []
        self.images = []
        self.visual_bytes = 0
        self.total = 0
        self.count = 0
        self.expanded = 0

    def image(self, im, loc):
        if len(self.images) >= MAX_VISUALS or self.visual_bytes >= MAX_VISUAL_BYTES:
            return False
        im.thumbnail((1800, 1800))
        im = ImageOps.exif_transpose(im).convert("RGBA")
        rgb = Image.new("RGB", im.size, "white")
        rgb.paste(im, mask=im.getchannel("A"))
        f = io.BytesIO()
        rgb.save(f, "JPEG", quality=91)
        b = f.getvalue()
        size = 4 * ((len(b) + 2) // 3)
        if self.visual_bytes + size > MAX_VISUAL_BYTES:
            return False
        self.visual_bytes += size
        self.images.append(
            dict(
                id="V%d" % (len(self.images) + 1),
                source=loc,
                sha256=sha(b),
                data=base64.b64encode(b).decode(),
            )
        )

        return True

    def exclude_path(self, name, link=False):
        if secret.search(name):
            self.blocked.append("보호된 경로 · 민감정보 의심")
            return
        label = display_name(name)
        parts = PurePosixPath(name).parts
        clutter = HARMLESS | {"__MACOSX", ".DS_Store", "__pycache__", "node_modules",
                   "vendor", "dist", "build", "target", "coverage"}
        cleaned = "/".join("metadata" if p in clutter or p.startswith("._") else p for p in parts)
        if not link and not name.startswith("/") and cleaned != name and safe(cleaned):
            self.skip.append(label + " · 시스템 또는 빌드 파일")
        else:
            self.blocked.append(label + " · 보호된 경로 또는 링크")

    def file(self, p, n, spec=None, lines=None):
        if p.name.startswith(".") and p.name.lower() in HARMLESS and not p.is_symlink():
            self.skip.append(display_name(n) + " · 설정 파일")
            return
        if (
            not safe(n)
            or p.is_symlink()
            or p.name.lower().endswith(
                (".app", ".bundle", ".framework", ".photoslibrary")
            )
        ):
            self.exclude_path(n, p.is_symlink())
            return
        if p.is_dir():
            for sub in sorted(p.iterdir()):
                self.file(sub, n + "/" + sub.name)
            return
        check(p.is_file(), "일반 파일만 선택 가능")
        self.total += p.stat().st_size
        check(self.total <= 512 * Mi, "선택한 파일 합계 512 MiB 초과")
        with os.fdopen(os.open(p, os.O_RDONLY | os.O_NOFOLLOW), "rb") as f:
            if not spec and not lines and p.stat().st_size > 4*Mi and p.suffix.lower() in (".txt",".csv",".tsv",".md",".json",".jsonl",".py",".js",".ts",".swift",".log",".xml",".html",".sql"):
                idx="R%d"%(len(self.items)+1)
                encoding=text_encoding(f, p.suffix.lower())
                if not encoding:
                    self.skip.append(display_name(n)+" · 텍스트 인코딩 미지원")
                    return
                f.seek(0)
                dec=codecs.getincrementaldecoder(encoding)()
                digest=hashlib.sha256()
                raw=hashlib.sha256()
                tail=""
                size=0
                self.count+=1
                check(self.count<=3000 and len(n.encode())<=500,"파일 또는 경로 한도 초과")
                with (Path(self.spool.name)/idx).open("xb") as out:
                    while True:
                        b=f.read(Mi)
                        raw.update(b)
                        v=dec.decode(b,final=not b)
                        check(not re.search(r"[\x00-\x08\x0e-\x1f]",v) and not secret.search(tail+v),f"{display_name(n)} · 바이너리 또는 민감정보 의심")
                        tail=(tail+v)[-8192:]
                        chunk=v.encode()
                        size+=len(chunk)
                        check(size<=512*Mi,"텍스트 한도 초과")
                        digest.update(chunk)
                        out.write(chunk)
                        if not b:break
                self.items.append(dict(id=idx,name=n,mode="text",sha256=raw.hexdigest(),text="",stored=digest.hexdigest(),size=size))
                return
            b = f.read(512 * Mi + 1)
            check(len(b)<=512*Mi,"첨부 크기 초과")
        self.add(n, b, spec, 0, lines)

    def optional(self, p):
        """A stored project file must not stop every new job. Protected content is not sent."""
        kept = [len(rows) for rows in (self.items, self.skip, self.images, self.blocked)]
        size, reason = self.visual_bytes, ""
        used = self.total, self.count, self.expanded
        try:
            self.file(p, p.name)
            if len(self.blocked) > kept[3]:
                reason = "보호된 경로 또는 이름"
        except ValueError as exc:
            reason = str(exc).rpartition(" · ")[2][:80]
        if reason:
            for rows, count in zip((self.items, self.skip, self.images, self.blocked), kept):
                del rows[count:]
            self.visual_bytes = size
            # The next file takes the same ID and must not pay for this one.
            self.total, self.count, self.expanded = used
            for path in Path(self.spool.name).iterdir():
                if int(path.name[1:]) > len(self.items):
                    path.unlink()
            self.skip.append(f"프로젝트 자료 제외 · {display_name(p.name)} · {reason}")

    def add(self, n, b, spec=None, depth=0, lines=None):
        # A malformed leaf must not leave orphan visuals or shift later R/V IDs.
        start, size = len(self.images), self.visual_bytes
        item_start, skip_start = len(self.items), len(self.skip)
        try:
            self.extract(n, b, spec, depth, lines)
        except (MalformedDocument, XLRDError, InvalidFileException, struct.error,
                subprocess.CalledProcessError, subprocess.TimeoutExpired,
                Image.DecompressionBombWarning, Image.DecompressionBombError, NotImplementedError,
                OSError, SyntaxError, json.JSONDecodeError, UnicodeDecodeError, KeyError,
                pdf.PdfiumError, zipfile.BadZipFile, tarfile.TarError, EOFError,
                lzma.LZMAError, zlib.error) as exc:
            if isinstance(exc, OSError) and exc.errno is not None:
                raise
            if lines or spec:
                raise
            # Protected paths and cumulative decompression costs are security
            # checks, even when the enclosing archive is later found damaged.
            del self.items[item_start:]
            del self.skip[skip_start:]
            del self.images[start:]
            self.visual_bytes = size
            large = isinstance(exc, (Image.DecompressionBombWarning, Image.DecompressionBombError))
            self.skip.append(display_name(n) + (" · 이미지가 1억 2천만 화소를 초과" if large else " · 파일 형식 또는 내용 오류"))

    def extract(self, n, b, spec, depth, lines):
        self.count += 1
        check(self.count <= 3000, "최대 3000개 파일")
        if not safe(n) or "/.git/" in n:
            self.exclude_path(n)
            return
        n = unicodedata.normalize("NFC", n)
        check(len(n.encode()) <= 500, "경로가 너무 깁니다")
        if not b and not (spec or lines):
            self.skip.append(display_name(n) + " · 빈 파일")
            return
        ext = Path(n).suffix.lower()
        stream = io.BytesIO(b)
        idx = "R%d" % (len(self.items) + 1)
        start = len(self.images)
        mode = "text"
        parts = []

        def put(loc, v):
            if v and v.strip():
                if len(v) > 64*Mi or len(parts) > 30000:
                    raise ValueError(
                        "파일이 큽니다. --ref-lines 또는 --ref-pages를 사용하세요"
                    )
                parts.append((loc, v))

        omitted_visuals = damaged_visuals = 0

        def pic(load, loc, optional=False):
            nonlocal omitted_visuals, damaged_visuals
            if args.text_only:
                return
            if len(self.images) < MAX_VISUALS and self.visual_bytes < MAX_VISUAL_BYTES:
                try:
                    if self.image(load(), idx + " " + loc):
                        return
                except (OSError, SyntaxError, pdf.PdfiumError, zipfile.BadZipFile,
                        EOFError, zlib.error, lzma.LZMAError, NotImplementedError) as exc:
                    # Preserve readable pages. Never mask a host I/O failure,
                    # a mandatory image failure or a safety/size check.
                    if not optional or (isinstance(exc, OSError) and exc.errno is not None):
                        raise
                    damaged_visuals += 1
                    return
            if optional:
                omitted_visuals += 1
            else:
                raise ValueError("이미지 전송량을 초과했습니다. 단독 이미지는 요청을 나누어 첨부하세요.")

        check(not spec or b"%PDF-" in b[:1024], "--ref-pages에는 PDF만 지정하세요")
        if lines:
            v = b.decode("utf-8-sig").splitlines(keepends=True)
            check(len(v) > 0 and all("\0" not in l for l in v), "UTF-8 텍스트 전용")
            selected = pages(lines, len(v))
            check(len(selected) <= 20000, "줄 수 초과")
            mode = "lines"
            for k in selected:
                put("L" + str(k), v[k - 1])
        elif b[:5] == b"%PDF-" or ext == ".pdf":

            doc = pdf.PdfDocument(b)
            mode = "PDF"
            sel = pages(spec, len(doc))
            check(len(sel)<=1000,"--ref-pages로 최대 1000페이지 선택")
            if not args.text_only and len(sel)+start>48:
                print("긴 PDF는 텍스트로 색인하고 텍스트가 없는 페이지를 우선 이미지로 첨부합니다.")
            for k in sel:
                page = doc[k - 1]
                loc = "p." + str(k)
                txt = page.get_textpage().get_text_bounded()
                put(loc, txt)
                if not args.text_only and (len(sel)+start<=48 or not txt.strip()):
                    w, h = page.get_size()
                    pic(lambda: page.render(scale=min(2.2, 1800 / max(w, h))).to_pil(), loc, optional=True)
                elif not txt.strip():
                    self.skip.append(display_name(n) + " " + loc + " · 텍스트 없음")
            doc.close()
        elif ext in (
            ".docx",
            ".pptx",
            ".xlsx",
            ".hwpx",
            ".odt",
            ".ods",
            ".odp",
            ".epub",
            ".zip",
            ".docm",
            ".xlsm",
            ".pptm",
        ) or b.startswith(b"PK\x03\x04"):
            z = zipfile.ZipFile(stream)
            entries = z.infolist()
            check(len(entries) <= 10000, "압축 항목 수 초과")
            self.expanded += sum(i.file_size for i in entries)
            check(self.expanded <= 512 * Mi, "압축 해제 한도 초과")
            check(
                not any(i.flag_bits & 1 for i in entries),
                "암호화 ZIP은 지원하지 않습니다",
            )
            names = sorted(z.namelist(), key=natural)
            if (
                "word/document.xml" in names
                or "ppt/presentation.xml" in names
                or any(re.match("Contents/section[0-9]+.xml", x) for x in names)
            ):
                mode = "document-text+media"
                seen_notes = set()
                for x in names:
                    if re.fullmatch(
                        r"word/(document|header\d+|footer\d+|footnotes|endnotes).xml|ppt/slides/slide\d+.xml|Contents/section\d+.xml",
                        x,
                    ):
                        put(x, flatten(xml(z.read(x))))
                        if x.startswith("ppt/slides/"):
                            put("speaker notes for " + x, speaker_notes(z, x, seen_notes))
                for place, text in side_parts(z, names):
                    put(place, text)
            elif "xl/workbook.xml" in names:
                import openpyxl

                mode = "cells+formulas"
                try:
                    book, stored = (
                        openpyxl.load_workbook(
                            io.BytesIO(b), read_only=True, data_only=saved, keep_links=False
                        )
                        for saved in (False, True)
                    )
                except (ValueError, IndexError, TypeError) as exc:
                    from defusedxml.common import DefusedXmlException
                    if isinstance(exc, DefusedXmlException):
                        raise
                    raise MalformedDocument() from exc
                for sheet in book.worksheets:
                    results = stored[sheet.title]
                    sheet.reset_dimensions()
                    results.reset_dimensions()
                    for row, known in zip(sheet.iter_rows(), results.iter_rows()):
                        put(
                            sheet.title,
                            " | ".join(
                                f"{c.coordinate}{c.value}" + ("" if v.value is None else f" → {v.value}")
                                if c.data_type == "f"
                                else f"{c.coordinate}={c.value}"
                                for c, v in zip(row, known)
                                if c.value is not None
                            ),
                        )
                        check(len(parts) < 30000, "시트가 너무 큽니다")
                book.close()
                stored.close()
                for place, text in side_parts(z, names):
                    put(place, text)
            elif "content.xml" in names or ext == ".epub":
                mode = "document-text"
                for x in names:
                    if x == "content.xml":
                        put(x, " ".join(xml(z.read(x)).itertext()))
                    elif x.lower().endswith((".xhtml", ".html", ".htm")):
                        put(x, prose(z.read(x)))
            else:
                if depth:
                    self.skip.append(display_name(n) + " · 중첩 압축")
                    return
                for i in entries:
                    if i.is_dir():
                        continue
                    name = zip_name(i)
                    if name.startswith("__MACOSX/") or not safe(name) or stat.S_ISLNK(i.external_attr >> 16):
                        self.exclude_path(name, stat.S_ISLNK(i.external_attr >> 16))
                        continue
                    try:
                        body = z.read(i)
                    except (NotImplementedError, zipfile.BadZipFile, zlib.error, EOFError):
                        self.skip.append(display_name(name) + " · 압축 형식 미지원 또는 손상")
                        continue
                    self.add(n + "/" + name, body, None, 1)
                return
            for x in names:
                if (
                    re.match(
                        r"^(word/media|ppt/media|xl/media|BinData|Pictures)/.*\.(png|jpg|jpeg|webp|bmp|gif)$",
                        x,
                        re.I,
                    )
                    and not args.text_only
                ):
                    pic(lambda: Image.open(io.BytesIO(z.read(x))), x, optional=True)
        elif ext in (".tar", ".tgz", ".gz", ".bz2", ".xz"):
            if depth:
                self.skip.append(display_name(n) + " · 중첩 압축")
                return
            import bz2

            read = {
                ".gz": gzip.open,
                ".tgz": gzip.open,
                ".xz": lzma.open,
                ".bz2": bz2.open,
            }.get(ext)
            raw = read(stream, "rb").read(64 * Mi + 1) if read else b
            check(len(raw) <= 64 * Mi, "압축 해제 한도 초과")
            if (
                ext in (".tar", ".tgz")
                or raw[257:262] == b"ustar"
                or n.lower().endswith((".tar.gz", ".tar.xz", ".tar.bz2"))
            ):
                with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as tar:
                    for t in tar:
                        if t.isdir():
                            continue
                        name = t.name.removeprefix("./")
                        if not t.isfile() or not safe(name):
                            self.exclude_path(name, not t.isfile())
                            continue
                        self.expanded += t.size
                        check(self.expanded <= 512 * Mi, "압축 해제 한도 초과")
                        self.add(n + "/" + name, tar.extractfile(t).read(), None, 1)
            else:
                self.add(n.rsplit(".", 1)[0], raw, None, 1)
            return
        elif ext == ".xls":
            import xlrd

            mode = "cached-cells"
            for sheet in xlrd.open_workbook(file_contents=b).sheets():
                for r in range(sheet.nrows):
                    put(sheet.name + " row " + str(r + 1), str(sheet.row_values(r)))
        elif ext == ".hwp":
            import olefile

            mode = "HWP5-text"
            with olefile.OleFileIO(stream) as ole:
                flags = int.from_bytes(
                    ole.openstream("FileHeader").read(40)[36:40], "little"
                )
                check(not flags & 6, "암호/배포용 HWP 제외")
                for path in sorted(ole.listdir(), key=lambda p: natural("/".join(p))):
                    if path[0] != "BodyText":
                        continue
                    buf = ole.openstream(path).read()
                    if flags & 1:
                        dec = zlib.decompressobj(-15)
                        buf = dec.decompress(buf, 8 * Mi)
                        check(dec.eof, "HWP 압축 한도")
                    j = 0
                    while j + 4 <= len(buf):
                        h = int.from_bytes(buf[j : j + 4], "little")
                        j += 4
                        size = h >> 20
                        if size == 4095:
                            size = int.from_bytes(buf[j : j + 4], "little")
                            j += 4
                        if h & 1023 == 67:
                            put(
                                path[-1],
                                re.sub(
                                    "[\x00-\x1f]",
                                    " ",
                                    buf[j : j + size].decode("utf-16le", "replace"),
                                ),
                            )
                        j += size
        elif ext in (".doc", ".rtf", ".ppt"):
            mode = "legacy-text"
            if ext == ".ppt":
                import olefile, struct

                with olefile.OleFileIO(stream) as o:
                    buf = o.openstream("PowerPoint Document").read()
                j = 0
                while j + 8 <= len(buf):
                    ver, typ, size = struct.unpack_from("<HHI", buf, j)
                    j += 8
                    if ver & 15 == 15:
                        continue
                    if typ in (4000, 4008):
                        put(
                            "record " + str(j),
                            buf[j : j + size].decode(
                                "utf-16le" if typ == 4000 else "cp1252", "replace"
                            ),
                        )
                    j += size
            else:
                proc = subprocess.run(
                    [
                        "/usr/bin/textutil",
                        "-convert",
                        "txt",
                        "-noload",
                        "-nostore",
                        "-stdin",
                        "-stdout",
                        "-format",
                        ext[1:],
                    ],
                    input=b,
                    capture_output=True,
                    timeout=20,
                    check=True,
                )
                put("body", proc.stdout.decode())
        elif ext in (
            ".jpg",
            ".jpeg",
            ".png",
            ".heif",
            ".heic",
            ".tif",
            ".tiff",
            ".bmp",
            ".webp",
            ".gif",
            ".avif",
            ".ico",
        ) or b.startswith((b"\x89PNG", b"\xff\xd8")):
            mode = "image"
            if not args.text_only:
                im = Image.open(stream)
                if getattr(im, "n_frames", 1) > 1:
                    self.skip.append(display_name(n) + " · 첫 프레임만 처리")
                pic(lambda: im, "image")
        elif ext == ".ipynb":
            mode = "notebook-source"
            notebook = json.loads(b)
            cells = notebook.get("cells") if isinstance(notebook, dict) else None
            if not isinstance(cells, list):
                raise KeyError("cells")
            for i, c in enumerate(cells):
                source = c.get("source") if isinstance(c, dict) else None
                if isinstance(source, list) and all(isinstance(x, str) for x in source):
                    source = "".join(source)
                if not isinstance(source, str):
                    raise KeyError("source")
                put("cell " + str(i + 1), source)
        else:
            enc = "utf-16" if b.startswith((b"\xff\xfe", b"\xfe\xff")) else "utf-8-sig"
            try:
                v = b.decode(enc)
            except UnicodeError:
                try:
                    v = (
                        b.decode("cp949")
                        if ext in (".txt", ".csv", ".tsv", ".md", ".srt")
                        else ""
                    )
                except UnicodeError:
                    v = ""
            if not re.search("[\x00-\x08\x0e-\x1f]", v):
                put("", v)
        if damaged_visuals:
            if parts or len(self.images) > start:
                put("첨부 처리 내역", f"시각 자료 {damaged_visuals}개는 손상 또는 형식 문제로 읽지 못했습니다.")
            self.skip.append(display_name(n) + f" ({damaged_visuals}) · 시각 자료 손상 또는 형식 미지원")
        if omitted_visuals:
            notice = f"시각 자료 {omitted_visuals}개는 전송 한도로 분석에서 제외되었습니다."
            if parts or len(self.images) > start:
                put("첨부 처리 내역", notice)
            self.skip.append(display_name(n) + f" ({omitted_visuals}) · 시각 자료 전송 한도")
        txt = "\n".join(("[" + k + "]\n" if k else "") + v for k, v in parts)
        if not txt and len(self.images) == start:
            if omitted_visuals or damaged_visuals:
                return
            self.skip.append(display_name(n) + " · 읽을 내용 없음/미지원")
            return
        check(not secret.search(txt), f"{display_name(n)} · 민감정보 의심. 전송 중단")
        self.items.append(dict(id=idx, name=n, mode=mode, sha256=sha(b), text=txt))


def main():
    global args
    p = argparse.ArgumentParser(
        prog="lidrelay",
        description="실행 Mac 전용. --ref @파일명 은 비공개 inbox, 나머지는 현재 경로 기준. submit은 ~/LidRelay-Projects 기준.",
    )
    p.add_argument("command", choices=["submit","run","document","agent"])
    p.add_argument("--formats")
    p.add_argument("--automatic",action="store_true")
    p.add_argument("--keep-layout", action="store_true", help="PPTX 원본의 텍스트만 수정")
    p.add_argument("project")
    p.add_argument("request")
    p.add_argument("--ref", action="append", default=[], metavar="FILE_OR_DIR")
    p.add_argument(
        "--ref-lines",
        action="append",
        nargs=2,
        default=[],
        metavar=("UTF8_FILE", "1-50,70"),
    )
    p.add_argument(
        "--ref-pages", action="append", nargs=2, default=[], metavar=("PDF", "1-3,5")
    )
    p.add_argument("--auto-resume",action="store_true")
    p.add_argument("--max-wait",metavar="12h")
    p.add_argument("--verify-web",action="store_true",help="신뢰하는 npm 프로젝트만 테스트 및 빌드")
    p.add_argument("--scope", action="append", default=[])
    p.add_argument(
        "--profile", choices=["economy", "balanced", "deep"], default="balanced"
    )
    p.add_argument(
        "--new", action="store_true", help="실행 Mac ~/LidRelay-Projects에 새 Git 프로젝트 생성"
    )
    p.add_argument("--text-only", action="store_true", help="사진·페이지 이미지 제외")
    p.add_argument("--preview", action="store_true", help="실행 Mac에서 목록만 확인, 모델 호출 없음")
    p.add_argument(
        "--yes", action="store_true", help="표시된 자료의 클라우드 전송에 동의"
    )
    args = p.parse_intermixed_args()
    args.request = args.request.lstrip()
    try:
        optional = set(json.loads(os.environ.get("LIDRELAY_OPTIONAL_REFS") or "[]"))
    except ValueError:
        optional = set()
    if args.command=="document":
        check(args.formats and not (args.scope or args.verify_web or args.new),"문서 옵션 오류")
        print("문서 출력 ·",args.formats.upper())
    else:
        check(args.formats is None,"개발 명령에서는 --formats 사용 불가")
    if args.command=="agent":
        check(not (args.scope or args.new or args.verify_web or args.keep_layout), "자율 실행 옵션을 확인하세요.")
        print("자동 선택 · 요청과 참고 자료를 확인한 뒤 실행 방식을 결정합니다." if args.automatic else "자율 실행 · 격리된 작업 폴더 · 외부 요청은 승인 후 실행")
    if args.max_wait:
        m=re.fullmatch(r"([1-9][0-9]{0,6})([smhd])",args.max_wait)
        check(args.auto_resume and m and int(m[1])*dict(s=1,m=60,h=3600,d=86400)[m[2]]<=604800,"--auto-resume --max-wait 12h 형식, 최대 7일")
    if args.command == "run":
        check(not args.new, "--new는 submit 전용입니다")
        args.project = str(Path(args.project).resolve())
    check(not secret.search(args.request), "요청에 민감정보 의심")
    check(
        args.request.strip() and len(args.request.encode()) <= 30000,
        "요청은 1~30000바이트",
    )
    check(not any(ord(c) < 32 for c in args.project), "프로젝트 이름 오류")
    check(not (args.new and args.verify_web), "기존 npm 프로젝트에서만 --verify-web 사용 가능")
    if args.verify_web:print("검토 후 임시 복사본에서 기존 npm test/build 명령을 실행합니다.")
    slide_packet = {}
    if args.keep_layout:
        check(args.command=="document" and args.formats=="pptx" and len(args.ref)==1
              and not args.ref_pages and not args.ref_lines,
              "--keep-layout에는 --ref로 PPTX 한 개를 지정하세요.")
    pack = Packet()
    # Editable text is the first extract even if supporting notes came first.
    single_deck = sum(Path(path).suffix.lower()==".pptx" for path in args.ref)==1
    if args.automatic and single_deck:
        args.ref.sort(key=lambda path:Path(path).suffix.lower()!=".pptx")
    for f, spec, lines in (
        [(x, None, None) for x in args.ref]
        + [(x, y, None) for x, y in args.ref_pages]
        + [(x, None, y) for x, y in args.ref_lines]
    ):
        if f.startswith("@"):
            rel = Path(f[1:])
            check(rel.parts and not rel.is_absolute() and ".." not in rel.parts, "잘못된 inbox 경로")
            v = Path(__file__).resolve().parent / "inbox" / rel
        else:
            v = Path(f).expanduser()
        if not v.is_absolute():
            v = Path.cwd() / v
        check(
            not v.is_symlink()
            and not any(
                q.is_symlink()
                for q in v.parents
                if q not in (Path("/tmp"), Path("/var"))
            ),
            "심볼릭 링크 대신 실제 경로를 선택하세요",
        )
        check(not (spec or lines) or v.is_file(), "--ref-pages는 PDF 파일 전용")
        check(
            v.resolve()
            not in (
                Path("/"),
                Path.home(),
                Path.home() / "Downloads",
                Path.home() / "Documents",
                Path.home() / "Desktop",
            )
            and v.name not in ("", ".", ".."),
            "전체 홈, 다운로드, 문서, 데스크탑은 선택할 수 없습니다",
        )
        automatic_deck = (args.automatic and args.command=="agent" and single_deck and
                          not args.ref_pages and not args.ref_lines and v.suffix.lower()==".pptx" and v.is_file())
        if args.keep_layout or automatic_deck:
            check(v.is_file() and safe(v.name) and v.suffix.lower()==".pptx" and v.stat().st_size<=512*Mi,
                  "일반 PPTX 파일 한 개를 지정하세요 (최대 512MiB).")
            root = Path(__file__).resolve().parent
            result = subprocess.run([str(root/"doc-runtime/bin/python"),"-I","-B",
                                     str(root/"ppt-edit.py"),"extract",str(v)],
                                    capture_output=True,timeout=45)
            check(result.returncode==0 or automatic_deck,"PPTX 텍스트 추출 실패 · 원본 형식과 크기를 확인하세요.")
            found = json.loads(result.stdout) if result.returncode==0 else {}
            runs = found.get("slide_runs")
            check(not any(secret.search(value) for value in (runs or {}).values()) and
                  not secret.search("".join((runs or {}).values())), f"{display_name(v.name)} · 민감정보 의심")
            if not runs and automatic_deck:
                # Scanned slides have no editable text. Read their pictures as references.
                pack.file(v, v.name)
                continue
            check(runs, "편집 가능한 텍스트가 없는 PPTX입니다. 이미지로만 된 자료는 새 문서로 요청하세요.")
            slide_packet = found
            large_deck=len(result.stdout)>64000
            if large_deck:
                slide_packet["slide_runs"]={}
                slide_packet["indexed_slides"]=True
            slide_packet["slide_path"]=str(v)
            if automatic_deck or large_deck:
                text="\n".join(json.dumps([key,value],ensure_ascii=False) for key,value in runs.items()) if large_deck else "\n".join(runs.values())
                beside=beside_slides(v)
                check(not secret.search(beside), f"{display_name(v.name)} · 민감정보 의심")
                text+=beside
                pack.items.append(dict(id="R1",name=v.name,mode="pptx",text=text,sha256=slide_packet["slide_source"]))
                print("PPTX · 원본 편집 또는 다른 형식으로 활용",v.name)
            else:
                print("원본 유지 · PPTX 텍스트만 편집",v.name,len(runs),"개 구간")
            print("세 서비스에는 슬라이드 본문 텍스트를 전달합니다. 원본은 작업 폴더에 보관합니다.")
        elif f in optional:
            pack.optional(v)
        else:
            pack.file(v, v.name, spec, lines)
    if pack.blocked and args.yes and not args.preview:
        raise ValueError("첨부 확인 필요 · " + pack.blocked[0] + " 항목을 제거한 뒤 다시 보내세요.")
    pack.skip = pack.blocked + pack.skip
    for s in pack.skip[:20]:
        print("제외:", s)
    if pack.skip:
        print("제외/부분 처리:", len(pack.skip))
    check(
        slide_packet or pack.items or not (args.ref or args.ref_pages or args.ref_lines),
        "읽을 수 있는 첨부가 없습니다. " + (pack.skip[0] if pack.skip else "파일 내용을 확인하세요."),
    )
    for e in pack.items:
        print(
            e["id"],
            e["name"],
            e["mode"],
            e.get("size",len(e["text"].encode())),
            "bytes",
            e["sha256"][:12],
        )
    for e in pack.images:
        print(e["id"], e["source"], "JPEG")
    # Keep extracts on disk. Only metadata crosses the worker pipe.
    indexed=slide_packet.get("indexed_slides",False) or any("stored" in e for e in pack.items) or sum(len(e["text"].encode()) for e in pack.items)>32000 or len(pack.items)>60
    if indexed:
        for e in pack.items:
            if "stored" in e:continue
            blob=e["text"].encode()
            (Path(pack.spool.name)/e["id"]).write_bytes(blob)
            e.update(text="",stored=sha(blob),size=len(blob))
        check(sum(e["size"] for e in pack.items)<=512*Mi,"추출 텍스트 512MiB 초과")
        print("분할 검색 · 실행 Mac에 추출문 저장, 필요한 구간만 모델에 전달")
    obj = dict(
        spool=Path(pack.spool.name).name if indexed else None,
        version=1,
        **({"agent":True,"automatic":args.automatic} if args.command=="agent" else {}),
        **slide_packet,
        **({"document_formats":args.formats.split(",")} if args.command=="document" else {}),
        project=args.project,
        new=args.new,
        request=args.request,
        profile=args.profile,
        auto_resume=args.auto_resume, max_wait=args.max_wait,
        verify_web=args.verify_web,
        scopes=args.scope,
        items=pack.items,
        images=pack.images,
        omitted=len(pack.skip),
        attachment_notes=[s[-180:] for s in pack.skip[:100]] + (
            [f"{len(pack.skip)-100} · 추가 항목"] if len(pack.skip)>100 else []
        ),
    )
    body = json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode()
    check(len(body)<=40*Mi,"이미지 및 메타데이터 전송량 초과")
    print("실행 Mac:", args.project, args.profile, "전송량:", len(body), "bytes")
    if not slide_packet:
        print(
            "Claude·Codex·Antigravity: 요청, 소스, 파일명, 발췌 및 분석 결과 공유. 큰 자료는 모델별 검색과 발췌로 전달, 이미지는 Codex에만 제공. 결과에는 인용이 포함될 수 있습니다."
        )
        print(
            "원본은 Git과 결과 공유에 복사하지 않습니다. 표/서식 등 변환 손실 가능. 이미지 속 개인정보는 직접 확인하세요."
        )
    if args.text_only:
        print("텍스트 전용: 모든 시각 정보 제외")
    if args.preview:
        return
    if not args.yes and input(
        "세 서비스에 위 범위로 전송하시겠습니까? [y/N] "
    ).strip().lower() not in ("y", "yes"):
        return
    sys.stdout.flush()
    data = (sha(body) + "\n").encode() + body
    sys.exit(
        subprocess.run(
            [str(Path(__file__).resolve().with_name("lidrelay-runner")), "receive"],
            input=data,
        ).returncode
    )


if __name__ == "__main__":
    try:
        main()
    except (Exception, KeyboardInterrupt) as ex:
        print(
            "중단:",
            type(ex).__name__,
            str(ex)[:180]
            if isinstance(ex, (ValueError, OSError))
            else "파일 형식/암호/연결을 확인하세요",
            file=sys.stderr,
        )
        sys.exit(2)
