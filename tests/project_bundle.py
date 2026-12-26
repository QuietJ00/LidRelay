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
