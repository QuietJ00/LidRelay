"""Fixture beyond the old 100-slide cutoff, with no personal documents."""
import json
import subprocess
import sys
import tempfile
from pathlib import Path
from pptx import Presentation
from pptx.util import Inches

root = Path(__file__).resolve().parents[1]
with tempfile.TemporaryDirectory() as tmp:
    slides = Presentation()
    for i in range(101):
        slide = slides.slides.add_slide(slides.slide_layouts[6])
        slide.shapes.add_textbox(Inches(12 if i == 100 else 1), Inches(1),
                                 Inches(3), Inches(1)).text = str(i)
    slides.save(Path(tmp)/'document.pptx')
    result = json.loads(subprocess.check_output(
        [sys.executable, '-IB', root/'layout_check.py', 'pptx', 'new'], cwd=tmp))
    assert result['errors'] == ['slide 101 box 1 outside slide'], result
    print('PASS slide 101')


import runpy
web = runpy.run_path(str(root/'agent_http.py'))
url = 'https://developer.mozilla.org/api/v1/search?q=sample'
for malformed in ('{"documents":[{"title":"end', '{"documents":[{}]}', '{"documents":null}'):
    assert isinstance(web['extract'](url, malformed), str)
assert web['extract']('https://example.org/', '<html><script>bad()</script>Body</html>') == 'Body'
assert web['extract']('https://example.org/', '<!-- x -->\n<!DOCTYPE html><html><script>bad()</script>Body</html>') == 'Body'
decode = web['decode']
assert decode('한국어'.encode('cp949'), 'text/html; charset=euc-kr') == '한국어'
assert decode('<meta charset="euc-kr">한국어'.encode('cp949'), 'text/html').endswith('한국어')
assert decode('한국어'.encode(), '') == '한국어'
for data, kind in ((b'%PDF-1.7 x', 'text/plain'), (b'x', 'image/png'), (b'\0\1\2', '')):
    try:
        decode(data, kind)
    except ValueError as error:
        assert '텍스트가 아닌' in str(error)
    else:
        raise AssertionError(kind)
print('PASS public search parsing')
