"""Run with doc-runtime Python. No network or credentials."""
import json
import subprocess
import sys
import tempfile
from pathlib import Path
from PIL import Image
from pypdf import PdfReader
from zipfile import ZipFile

root = Path(__file__).resolve().parents[1]
figures = [
    dict(kind='flow', title='처리 순서', labels=['입력', '검증', '완료']),
    dict(kind='bar', title='분기별 변화 (%)', labels=['1분기', '2분기', '3분기'], values=[-2, 5, 8]),
    dict(kind='line', title='측정 시간 (초)', labels=['A', 'B', 'C'], values=[30, 25, 12]),
    dict(kind='image', id='V1'),
    dict(kind='timing',title='사이클',labels=['lw','add'],rows=[['IF','ID','EX','MEM','WB','',''],['','IF','ID','ID','EX','MEM','WB']]),
    dict(kind='paths',title='JAL',labels=['링크','목표'],rows=[['PC','PC + 4','x5'],['PC','PC + 8','PC']]),
    dict(kind='fields',title='주소',labels=['Tag','Set','Byte'],widths=[22,6,4])
]
doc = dict(title='검증 자료', sections=[], slides=[], sheets=[])
for i,fig in enumerate(figures):
    name = '검토 '+str(i+1)
    doc['sections'].append(dict(heading=name, paragraphs=['검증용 본문입니다.'], visual=fig))
    doc['slides'].append(dict(title=name, bullets=['항목을 비교합니다.', '추세를 살펴봅니다.'], visual=fig))
    doc['sheets'].append(dict(name=name, rows=[['X','Y'],[1,2]], visual=fig))
with tempfile.TemporaryDirectory() as tmp:
    w = Path(tmp)
    Image.new('RGB',(180,410),'#58a').save(w/'V1.jpg')
    def run():
        (w/'input.json').write_text(json.dumps(doc))
        return subprocess.run([sys.executable,'-I','-B',str(root/'doc-render.py'),'pdf','docx','pptx','xlsx','txt','md'],cwd=w,capture_output=True)
    result=run()
    assert result.returncode==0,result.stderr
    pdf=PdfReader(w/'document.pdf')
    assert sum(len(page.images) for page in pdf.pages)>=len(figures)
    for ext in ('docx','pptx','xlsx'):
        with ZipFile(w/('document.'+ext)) as z:
            assert len([n for n in z.namelist() if '/media/' in n])>=len(figures)
    figures[4]['rows'][1].pop()
    assert run().returncode!=0
    figures[4]['rows'][1].append('WB')
    figures[1]['values']=[5]
    assert run().returncode!=0
    figures[1]['values']=[1,2,3]
    figures[3]['id']='../V1'
    assert run().returncode!=0
    print('PASS figures, images, six formats, invalid series and invalid ID')
