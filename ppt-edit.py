from copy import copy
from pathlib import Path, PurePosixPath
import re
import stat
from tempfile import NamedTemporaryFile
import unicodedata
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile, ZipInfo

from lxml import etree

_SLIDE = re.compile(r"ppt/slides/slide([0-9]+)\.xml")
_BAD_TEXT = re.compile(r"[\x00-\x1f\x7f-\x9f\u2028\u2029\ud800-\udfff\ufffe\uffff]")
_MAX_ARCHIVE = 512 << 20
_MAX_MEMBER = 64 << 20
_MAX_ENTRIES = 10_000
_NS_BASES = (
    "http://schemas.openxmlformats.org/{}/2006/main",
    "http://purl.oclc.org/ooxml/{}/main",
)


def _open(path: Path) -> ZipFile:
    if path.stat().st_size > _MAX_ARCHIVE:
        raise ValueError("ZIP exceeds the archive size limit")
    return ZipFile(path)


def _members(archive: ZipFile) -> list[ZipInfo]:
    members = archive.infolist()
    if len(members) > _MAX_ENTRIES or sum(i.file_size for i in members) > _MAX_ARCHIVE:
        raise ValueError("ZIP exceeds the entry count or total uncompressed size limit")
    paths: dict[str, bool] = {}
    for info in members:
        name = info.orig_filename
        directory = info.is_dir()
        path = name[:-1] if directory else name
        key = unicodedata.normalize("NFC", path).casefold()
        if (
            len(name) > 1024 or name != info.filename or "\\" in name or ":" in name
            or _BAD_TEXT.search(name) or key in paths
            or any(not part or part.endswith((".", " ")) for part in key.split("/"))
            or stat.S_IFMT(info.external_attr >> 16)
            not in (0, stat.S_IFDIR if directory else stat.S_IFREG)
        ):
            raise ValueError(f"Unsafe or duplicate ZIP path {name!r}")
        if (
            info.flag_bits & 1 or info.compress_type not in (ZIP_STORED, ZIP_DEFLATED)
            or info.file_size > _MAX_MEMBER
            or info.file_size > 1000 * max(info.compress_size, 1)
        ):
            raise ValueError(f"Unsupported ZIP entry or size limit exceeded for {name!r}")
        paths[key] = directory
    if any(paths.get(str(parent)) is False for key in paths
           for parent in PurePosixPath(key).parents):
        raise ValueError("A ZIP file path is also used as a directory")
    if 'ppt/presentation.xml' not in paths or '[content_types].xml' not in paths:
        raise ValueError("Missing PowerPoint package parts")
    return members


def _paragraphs(container, ns):
    for shape in container.xpath("p:sp | p:grpSp | p:graphicFrame", namespaces=ns):
        if shape.xpath("normalize-space(*/p:cNvPr/@hidden)", namespaces=ns) in ("1", "true"):
            continue
        if shape.tag == f"{{{ns['p']}}}grpSp":
            yield from _paragraphs(shape, ns)
        else:
            yield from shape.xpath(
                "p:txBody/a:p | "
                "a:graphic/a:graphicData/a:tbl/a:tr/a:tc/a:txBody/a:p",
                namespaces=ns,
            )


def _slide(data: bytes, number: str):
    parser = etree.XMLParser(load_dtd=False, resolve_entities=False, no_network=True,
                             huge_tree=False, strip_cdata=False)
    root = etree.fromstring(data, parser)
    tree = root.getroottree()
    if tree.docinfo.doctype:
        raise ValueError(f"DOCTYPE in slide {number}")
    for base in _NS_BASES:
        ns = {"p": base.format("presentationml"), "a": base.format("drawingml")}
        if root.tag == f"{{{ns['p']}}}sld":
            break
    else:
        raise ValueError(f"Invalid slide root in slide {number}")
    paragraphs = (p for shapes in root.xpath("p:cSld/p:spTree", namespaces=ns)
                  for p in _paragraphs(shapes, ns))
    runs = {}
    for p_index, paragraph in enumerate(paragraphs, 1):
        for r_index, run in enumerate(paragraph.xpath("a:r", namespaces=ns), 1):
            texts = run.xpath("a:t[not(*)]", namespaces=ns)
            if len(texts) == 1:
                runs[f"s{number}p{p_index}r{r_index}"] = texts[0]
    return tree, runs


def _texts(runs) -> dict[str, str]:
    return {key: node.xpath("string()", smart_strings=False) for key, node in runs.items()}


def _set_text(node, value: str | None) -> None:
    node.text = value
    for child in node:
        child.tail = None


def extract(source: Path) -> dict[str, str]:
    result = {}
    with _open(source) as archive:
        for info in _members(archive):
            if match := _SLIDE.fullmatch(info.filename):
                _, runs = _slide(archive.read(info), match[1])
                result.update({k:v for k,v in _texts(runs).items() if v.strip()})
    return result


def _verify(before: bytes, after: bytes, number: str, edits: dict[str, str]) -> None:
    old_tree, old_runs = _slide(before, number)
    new_tree, new_runs = _slide(after, number)
    if _texts(new_runs) != (_texts(old_runs) | edits):
        raise ValueError(f"Text verification failed for slide {number}")
    for runs in (old_runs, new_runs):
        for node in runs.values():
            _set_text(node, None)
    if etree.tostring(old_tree, method="c14n") != etree.tostring(new_tree, method="c14n"):
        raise ValueError(f"XML verification failed for slide {number}")


def render(source: Path, edits: dict[str, str], dest: Path) -> None:
    if not edits or any(not isinstance(v, str) or not v.strip() or _BAD_TEXT.search(v)
                        for v in edits.values()):
        raise ValueError("Provide nonempty replacement text without line breaks or controls")
    staged = None
    try:
        with _open(source) as original:
            members = _members(original)
            remaining, changed = set(edits), {}
            with NamedTemporaryFile(dir=dest.parent, delete=False) as temp:
                staged = Path(temp.name)
            with ZipFile(staged, "w") as output:
                output.comment = original.comment
                for info in members:
                    data = original.read(info)
                    if match := _SLIDE.fullmatch(info.filename):
                        tree, runs = _slide(data, match[1])
                        if keys := runs.keys() & remaining:
                            changes = {key: edits[key] for key in keys}
                            for key, value in changes.items():
                                _set_text(runs[key], value)
                            data = etree.tostring(tree, encoding="UTF-8", xml_declaration=True)
                            changed[info.filename] = (match[1], changes)
                            remaining.difference_update(keys)
                    output.writestr(copy(info), data)
            if remaining:
                raise ValueError(f"Unknown editable run IDs: {sorted(remaining, key=str)!r}")
            with _open(staged) as output:
                if _members(output) and output.namelist() != original.namelist():
                    raise ValueError("Output ZIP paths differ from source")
                for info in members:
                    name = info.filename
                    before, after = original.read(info), output.read(name)
                    if name in changed:
                        _verify(before, after, *changed[name])
                    elif before != after:
                        raise ValueError(f"Unexpected changes in {name!r}")
        staged.replace(dest)
    finally:
        if staged is not None:
            staged.unlink(missing_ok=True)
if __name__ == "__main__":
    import json
    import sys
    import hashlib
    from pathlib import Path
    from unicodedata import east_asian_width

    def units(text):
        return sum(2 if east_asian_width(c) in 'WF' else 1 for c in text)

    action, path, *args = sys.argv[1:]
    source = Path(path)
    digest = hashlib.sha256(source.read_bytes()).hexdigest()
    if action == 'extract':
        print(json.dumps({'slide_source': digest, 'slide_runs': extract(source)}, ensure_ascii=False))
    elif action == 'render':
        if args != [digest]:
            raise ValueError('Source digest mismatch')
        data = json.loads(Path('input.json').read_text())
        if not isinstance(data, dict) or set(data) != {'edits'} or not isinstance(data['edits'],dict):
            raise ValueError('Expected an edits object keyed by slide run IDs')
        runs = extract(source)
        edits = data['edits']
        changes = {k:v for k,v in edits.items() if k not in runs or runs[k]!=v}
        if not changes:
            raise ValueError('No text changed. Provide concrete text edits.')
        for key,value in changes.items():
            if key not in runs or not isinstance(value,str):
                raise ValueError('Invalid run ID or replacement')
            old = runs[key]
            # Korean letters are about twice as wide as Latin ones.
            if units(value)>max(units(old)+4, int(1.12*units(old))):
                raise ValueError(f'Shorten replacement for {key} to fit original layout')
        render(source, changes, Path('document.pptx'))
        print(f'{len(changes)}개 구간 수정 · 서식, 도형, 이미지 및 슬라이드 구조 대조 완료')
    else:
        raise ValueError('Invalid operation')
