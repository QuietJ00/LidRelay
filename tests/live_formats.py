"""Run with the isolated document runtime on a Mac."""
import base64
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from PIL import Image
from zipfile import ZipFile
from xml.etree import ElementTree
from pypdf import PdfReader
from docx import Document
from openpyxl import load_workbook

root = Path(__file__).resolve().parents[1]
with tempfile.TemporaryDirectory() as tmp:
    folder = Path(tmp)
    def run(script,*args):
        subprocess.run([sys.executable,'-I','-B',str(root/script),*args],cwd=folder,check=True)
    data = dict(title="수요 예측",theme="forest",
                sections=[dict(heading="예측과 실제",paragraphs=["예측 125 MW, 실제 100 MW. 초과 예측은 25 MW입니다."],
                               table=[["항목","수요 (MW)"],["실제","100"],["예측","125"]])],
                sheets=[dict(name="Demand",rows=[["Item","Demand (MW)"],["Actual",100],["Forecast",125],["Formula","=1+1"]])],
                slides=[dict(title="수요 예측",bullets=["예측 오차 25 MW"]),dict(title="Forecast",bullets=["Demand rose"],table=[["Item","MW"],["Actual",100]])])
    (folder/'input.json').write_text(json.dumps(data))
    run('doc-render.py','md','txt','pptx','pdf','docx','xlsx')
    with ZipFile(folder/'document.pptx') as package:
        tree=ElementTree.fromstring(package.read('ppt/slides/slide2.xml'))
        cells=tree.findall('.//{*}tcPr')
        assert cells
        for cell in cells:
            assert [edge.tag.split('}')[-1] for edge in cell[:4]]==['lnL','lnR','lnT','lnB']
    run('layout_check.py','pptx','new')
    with Image.open(folder/'proof-1-2.png') as sheet:
        # The body grid must survive downscaling and palette quantization.
        colors=sheet.convert('RGB').getcolors(256)
        assert any(n>200 and max(abs(a-b) for a,b in zip(rgb,(211,218,223)))<=4 for n,rgb in colors)
    assert "125" in PdfReader(folder/'document.pdf').pages[0].extract_text()
    assert Document(folder/'document.docx').tables[0].cell(2,1).text=='125'
    assert load_workbook(folder/'document.xlsx').active['B4'].data_type=='s'
    for ext in ('md','txt'):
        assert '125' in (folder/('document.'+ext)).read_text()
    for mode in ('page','grid','slide'):
        run('layout_check.py','live-'+mode)
        sample=folder/'slide.b64'
        assert sample.stat().st_size<=320000
        image=Image.open(io.BytesIO(base64.b64decode(sample.read_bytes(),validate=True)))
        assert image.width>=200 and image.height>=140 and image.convert('L').getextrema()[0]<130
        image.load()
        sample.unlink()
        print('PASS',mode)

    # Test the actual exported bytes, including captions, long labels and fallback layouts.
    Image.new('RGB',(840,420),'navy').save(folder/'V1.jpg')
    image={'kind':'image','id':'V1'}
    data['sections'][0].update(visual=image,caption='Measured demand')
    data['slides'][0]['visual']=image
    for i in range(3):
        data['slides'].append(dict(title=f'Case {i}',bullets=['First','Second','Third'],
                                   visual=image,caption='Visible caption',labels=['A','B','C']))
    data['slides'].append(dict(title='Steps',layout='steps',bullets=['One','Two','Three','Four']))
    (folder/'input.json').write_text(json.dumps(data))
    run('doc-render.py','md','txt','pptx','pdf','docx')
    for ext in ('md','txt'):
        assert 'Measured demand' in (folder/('document.'+ext)).read_text()
    assert 'Measured demand' in ' '.join(p.text for p in Document(folder/'document.docx').paragraphs)
    assert 'Measured demand' in ' '.join(p.extract_text() for p in PdfReader(folder/'document.pdf').pages)
    with ZipFile(folder/'document.pptx') as package:
        for n in (3,4,5,6):
            tree=ElementTree.fromstring(package.read(f'ppt/slides/slide{n}.xml'))
            words=[t.text for t in tree.findall('.//{*}t')]
            assert ('Four' if n==6 else 'Visible caption') in words
            if n==4:
                assert tree.find('.//{*}bg/{*}bgPr/{*}solidFill/{*}srgbClr').get('val')=='103B32'
            for shape in tree.findall('.//{*}xfrm'):
                pos,ext=shape.find('{*}off'),shape.find('{*}ext')
                if pos is None or ext is None:continue
                for axis,limit in [('x',960),('y',540)]:
                    assert 0<=int(pos.get(axis))<=int(pos.get(axis))+int(ext.get('c'+axis))<=limit*12700
