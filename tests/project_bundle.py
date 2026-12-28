"""Exercise the same ZIP reader used by the submission bridge without invoking its CLI."""
import json
import runpy
import sys
import tempfile
import zipfile
from io import BytesIO, TextIOWrapper
from pathlib import Path
from contextlib import redirect_stdout
from unittest.mock import patch

base = Path(__file__).resolve().parents[1]
with patch.object(sys, 'stdin', TextIOWrapper(BytesIO(b'{}'))), redirect_stdout(TextIOWrapper(BytesIO())):
    bridge = runpy.run_path(str(base / 'menu-submit.py'))
convert = bridge['web_project_bundle']
# Every layer must accept the same source files, or a whole upload is refused.
import re
rust = re.search(r'SOURCE: &str = "([^"]+)"', (base / 'runner/src/rules.rs').read_text())[1]
swift = re.search(r'extensions = Set\("([^"]+)"', (base / 'Paste.swift').read_text())[1]
assert bridge['SOURCES'] == set(rust.split()) == set(swift.split())
with tempfile.TemporaryDirectory() as d:
    source = Path(d)/'project.zip'
    def write(extra):
        with zipfile.ZipFile(source, 'w') as z:
            z.writestr('project/index.html', '<video></video>')
            z.writestr('project/app/model.tflite', b'\x00\x01')
            z.writestr('project/' + extra, b'\xef\xbb\xbfabc')
    for invalid in ('../untrusted.txt', '.env', 'app/../file', 'Index.html'):
        write(invalid)
        try:
            convert(source)
        except ValueError:
            continue
        raise AssertionError(invalid)
    write('자료/결과.csv')
    magic, header, data = convert(source).read_bytes().split(b'\n', 2)
    assert magic == b'LR2' and data == b'\x00\x01'
    assert json.loads(header)['sources']['자료/결과.csv'] == '\ufeffabc'
    with zipfile.ZipFile(source, 'w') as z:
        z.writestr('notes.md', 'Not a web project')
    assert convert(source) is None


if __name__ == '__main__' and len(sys.argv) == 2:
    with tempfile.TemporaryDirectory() as d:
        archive = Path(d) / 'project.zip'
        with zipfile.ZipFile(archive, 'w') as z:
            z.writestr('index.html', 'hello')
            z.writestr('logo.svg', '<svg/>')
            z.writestr('자료/측정 결과.csv', 'a,b')
            z.writestr('notes.pdf', 'excluded')
            z.writestr('app/model.tflite', bytes([0, 1, 2]))
            z.writestr('app/a.mp4', bytes([3, 4]))
        Path(sys.argv[1]).write_bytes(convert(archive).read_bytes())
