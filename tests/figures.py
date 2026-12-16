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
doc = dict(title='검증 자료', theme='plum', sections=[], slides=[], sheets=[])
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
    doc['sections'][0]['table']=[['표','단위'],['시간','초']]
    result=run()
    assert result.returncode==0,result.stderr
    from openpyxl import load_workbook
    sheet=load_workbook(w/'document.xlsx').active
    assert sheet['A1'].fill.fgColor.rgb.endswith('3C203D') and sheet.page_setup.fitToWidth==1
    with ZipFile(w/'document.docx') as z:
        xml=z.read('word/document.xml')
        assert b'w:tblHeader' in xml and b'3C203D' in xml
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

# The same CI step that checks Office readback also checks the presentation contract.
from pptx import Presentation
with tempfile.TemporaryDirectory() as tmp:
    w = Path(tmp)
    Image.new('RGB',(640,360),'#456').save(w/'V1.jpg')
    photo = dict(kind='image',id='V1')
    deck = dict(title='계획안',theme='amber',slides=[
        dict(title='무엇을 먼저 확인할까?',kicker='포럼',byline='연구팀',bullets=['운영 계획'],visual=photo),
        dict(title='현장에서 확인한 점',bullets=['사실','쟁점'],caption='연출 사진',visual=photo,source='자료 1',notes='발표 메모'),
        dict(title='운영 방식 비교',takeaway='내부 운영을 권고한다',bullets=['현장 담당자를 두는 방안을 선택한다.'],
             table=[['기준','A','B'],['담당','내부','외부'],['인원',1,2]]),
        dict(title='두 가지 방안의 현장 운영 비용과 위기 발생 시 대응 시간을 비교한다',layout='compare',bullets=['내부','직접 운영','외부','위탁 운영']),
        dict(title='실행 순서',layout='steps',bullets=['시작','종료']),
        dict(title='검토 결과',layout='editorial',bullets=['핵심 내용','확인한 사실']),
        dict(title='자료로 현장을 확인한다',kicker='근거',layout='case',caption='현장에서 촬영한 사진',
             visual=photo,bullets=['현장 기록 대조 결과가 일치한다.','추가 표본이 필요하다.','다음 주에 같은 위치에서 재측정한다.']),
        dict(title='교차 검토',layout='case',caption='두 번째 현장',visual=photo,bullets=['사례','차이','결정']),
        dict(title='직접 작성',layout='reserved',bullets=[]),
        dict(title='결론',bullets=['다음 주에 1차 시험을 진행한다.'])])
    def render():
        (w/'input.json').write_text(json.dumps(deck))
        return subprocess.run([sys.executable,'-IB',root/'doc-render.py','pptx'],cwd=w,capture_output=True)
    result=render()
    assert not result.returncode,result.stderr
    slides=Presentation(w/'document.pptx').slides
    assert len(slides)==len(deck['slides'])
    headline=slides[3].shapes[0].text.split('\v')
    assert len(headline)==2 and abs(len(headline[0])-len(headline[1]))<=6,headline
    assert ' '.join(headline)==deck['slides'][3]['title']
    assert any(x.has_text_frame and x.text=='연구팀' and x.left.pt>450 and x.top.pt<40 for x in slides[0].shapes)
    assert any(x.has_text_frame and x.text=='연출 사진' for x in slides[1].shapes)
    assert any(x.has_text_frame and x.text=='내부 운영을 권고한다' for x in slides[2].shapes)
    assert slides[1].notes_slide.notes_text_frame.text=='발표 메모'
    assert next(x.left for x in slides[6].shapes if x.shape_type==13)<next(x.left for x in slides[7].shapes if x.shape_type==13)
    assert any(x.has_table and x.table.cell(2,2).text=='2' for x in slides[2].shapes)
    assert any(x.has_text_frame and x.text=='자료 1' for x in slides[1].shapes)
    for i,slide in enumerate(slides):
        shapes=list(slide.shapes)
        for j,x in enumerate(shapes):
            for y in shapes[j+1:]:
                assert (x.left+x.width <= y.left or y.left+y.width <= x.left or
                        x.top+x.height <= y.top or y.top+y.height <= x.top), (i,j)
    check=json.loads(subprocess.check_output([sys.executable,'-IB',root/'layout_check.py','pptx','new'],cwd=w))
    assert len(check['images'])==(len(slides)+3)//4,check
    assert all((w/name).stat().st_size<=3000000 for name in check['images'])
    assert not check['errors'],check
    deck['slides'][2]['table'][1].pop()
    assert render().returncode!=0
    print('PASS cover, source, notes, native table, comparison, steps, editorial and geometry')
