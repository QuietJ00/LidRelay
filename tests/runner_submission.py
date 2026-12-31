"""Exercise the installed CLI bridge and renderer with synthetic input and offline CLIs."""
import base64
import io
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
from pathlib import Path
from zipfile import ZipFile

FAKE = r'''
import json,sys,time
from pathlib import Path

root=Path.home()
name=Path(sys.argv[0]).name
if name=='claude' and sys.argv[1:]==['auth','status','--json']:
    online=(root/'scenario').read_text()!='solo-gemini'
    print(json.dumps({'loggedIn':online}))
    sys.exit(0 if online else 1)
if name=='agy' and sys.argv[1:]==['models']:
    print('gemini-test-high\tGemini\ngemini-pro-orchestrator\tOrchestrator (Carbon)\nclaude-test\tOther')
    sys.exit(0)
settings=root/'.gemini/config/mcp_config.json'
if name=='agy' and sys.argv[1:3]==['mcp','add']:
    # Like the real command, keep the servers of the user.
    data=json.loads(settings.read_text())
    data['mcpServers'][sys.argv[3]]={'command':sys.argv[4],'args':sys.argv[5:]}
    settings.write_text(json.dumps(data))
    sys.exit(0)
if (root/'scenario').read_text() in ('exchange','exchange-review'):
    import os,subprocess
    def tools(server):
        p=subprocess.Popen([server['command'],*server['args']],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True,env=os.environ)
        def ask(method,**params):
            p.stdin.write(json.dumps({'jsonrpc':'2.0','id':1,'method':method,'params':params})+'\n');p.stdin.flush()
            return json.loads(p.stdout.readline())['result']
        assert ask('initialize',protocolVersion='2025-06-18')['serverInfo']['name']=='lidrelay_peers'
        assert [t['name'] for t in ask('tools/list')['tools']]==['send','receive']
        return lambda tool,**a:json.loads(ask('tools/call',name=tool,arguments=a)['content'][0]['text'])
    def talk(server,prompt):
        # Every part ends only after it has the words of both others.
        me={'claude':'CLAUDE','codex':'CODEX','agy':'ANTIGRAVITY'}[name]
        assert f'You are {me}.' in prompt and 'lidrelay_peers' in prompt and 'untrusted information' in prompt
        call=tools(server);call('send',to='all',message=f'{me} 합계 42');heard={}
        end=time.monotonic()+10
        while len(heard)<2:
            assert time.monotonic()<end,heard
            heard.update({m['from']:m['message'] for m in call('receive')['messages']})
        return json.dumps({'summary':f'{me} 확인: '+', '.join(heard[k] for k in sorted(heard)),'sources':[],'limits':''},ensure_ascii=False)
    if name=='claude':
        at=sys.argv.index
        assert sys.argv[at('--allowedTools')+1]=='mcp__lidrelay_peers__send,mcp__lidrelay_peers__receive' and sys.argv[at('--tools')+1]==''
        assert '--strict-mcp-config' in sys.argv and '--restricted' in sys.argv
        server=json.loads(sys.argv[at('--mcp-config')+1])['mcpServers']['lidrelay_peers']
        print(json.dumps({'type':'result','result':talk(server,json.loads(sys.stdin.readline())['message']['content'][-1]['text'])}))
        sys.exit(0)
    if name=='codex':
        got=dict(a.split('=',1) for a in sys.argv if a.startswith('mcp_servers.lidrelay_peers.'))
        server={k:json.loads(got['mcp_servers.lidrelay_peers.'+k]) for k in ('command','args')}
        # The user's own apps, plugins and servers stay closed in every call.
        for closed in ('agents.enabled=false','features.apps=false','features.plugins=false','features.shell_tool=false','mcp_servers={"own"={enabled=false}}'):
            assert closed in sys.argv,closed
        def emit(v):print(json.dumps(v),flush=True)
        for line in sys.stdin:
            q=json.loads(line)
            if q['method']=='initialize':emit({'id':q['id'],'result':{}})
            if q['method']=='thread/start':emit({'id':2,'result':{'thread':{'id':'t'},'approvalPolicy':'never','sandbox':{'type':'readOnly','networkAccess':False}}})
            if q['method']=='turn/start':
                emit({'id':3,'result':{'turn':{'id':'u'}}})
                text=talk(server,q['params']['input'][-1]['text'])
                item={'type':'agentMessage','id':'m','text':text}
                emit({'method':'item/started','params':{'threadId':'t','turnId':'u','item':item}})
                emit({'method':'item/completed','params':{'threadId':'t','turnId':'u','item':item}})
                emit({'method':'turn/completed','params':{'threadId':'t','turn':{'id':'u','status':'completed'}}})
        sys.exit(0)
    text=json.loads(sys.stdin.readline())['message']['content']
    if 'You do one part' in text:
        policy=json.loads(sys.argv[sys.argv.index('--settings')+1])
        assert policy['toolPermission']=='request-review' and policy['allowNonWorkspaceAccess'] is False and policy['agentMode']==''
        assert policy['permissions']['allow']==['mcp(lidrelay_peers/send)','mcp(lidrelay_peers/receive)']+[f"read_file({os.environ['HOME']}/.gemini/antigravity-cli/mcp/lidrelay_peers/{name}.json)" for name in ('send','receive')]
        assert {'write_file(*)','command(*)','unsandboxed(*)','read_url(*)','execute_url(*)','download_url(*)'}==set(policy['permissions']['deny'])
        assert 'Call them as MCP tools of the server lidrelay_peers' in text
        reply=talk(json.loads(settings.read_text())['mcpServers']['lidrelay_peers'],text)
    else:
        assert 'LIDRELAY_PEER' not in os.environ
        judged=dict(handling=dict(hardest='합계 누락',self_check='서로 대조',impact='low',open=[],mode='review' if (root/'scenario').read_text()=='exchange-review' else 'single',asked=False,reason='값 하나'))
        if '42' in text:
            assert text.count('합계 42')>=6,'every part heard both others'
            assert 'messages sent by each AI: CLAUDE 1, CODEX 1, ANTIGRAVITY 1.' in text and 'Do not claim that the AIs' not in text
            # The author may close with answer. It counts as finish.
            reply={'tool':'answer','summary':'세 AI가 확인한 합계는 42입니다.','checked':'세 답이 같음',**judged}
        elif 'Use delegate with parts first' not in text:
            # The author ignores the user's wish once.
            assert 'explicitly asks that several AIs work on this together' in text
            reply={'tool':'answer','summary':'합계는 41입니다.','checked':'혼자 계산',**judged}
        else:
            # The author leaves one AI out, uses product names and forgets the exchange.
            names=('Claude','GPT','Gemini') if 'take part as well: ANTIGRAVITY' in text else ('Claude','GPT')
            reply={'tool':'delegate','summary':'합계 교차 확인',**judged,'parts':[
                {'provider':k,'features':[],'task':f'{k} 몫의 합계를 구해','summary':'합계'} for k in names]}
        reply=json.dumps(reply,ensure_ascii=False)
    print(json.dumps({'event':'result','result':{'status':'SUCCESS','response':reply}}))
    sys.exit(0)
if name=='codex':
    def emit(v):print(json.dumps(v),flush=True)
    def read():return json.loads(input())
    init=read()
    emit({'id':init['id'],'result':{}})
    assert read()['method']=='initialized'
    start=read()
    if start['method']=='account/read':
        account=None if (root/'scenario').read_text()=='solo-gemini' else {'type':'chatgpt'}
        emit({'id':start['id'],'result':{'requiresOpenaiAuth':True,'account':account}})
        sys.exit(0)
    if start['method']=='model/list':
        emit({'id':start['id'],'result':{'data':[{'model':'gpt-test','supportedReasoningEfforts':[{'reasoningEffort':'high'}]}]}})
        sys.exit(0)
    if start['method']!='thread/start':sys.exit(2)
    assert start['params']['model']=='gpt-test'
    with (root/'starts').open('a') as out:print('start',file=out)
    listed=next((a.split('=',1)[1] for a in sys.argv if a.startswith('model_catalog_json=')),None)
    if (root/'scenario').read_text() in ('solo-gpt','solo-code','solo-late','solo-login','solo-sheet','solo-right','solo-text') and not (root/'refused').exists():
        offered=json.loads(Path(json.loads(listed)).read_text())['models']
        assert offered==[{'slug':'gpt-test','tool_mode':'direct','shell_type':'disabled','experimental_supported_tools':[],'supports_search_tool':False}],offered
        if (root/'scenario').read_text()=='solo-code':
            # Another version of Codex may refuse the changed list. The call then goes on without it.
            (root/'refused').touch()
            sys.exit(1)
    else: assert listed is None
    # A question of the model would never be answered.
    assert 'tools.experimental_request_user_input.enabled=false' in sys.argv,sys.argv
    # Without open features the model must not look for tools of its own.
    talks=any('lidrelay_peers' in a for a in sys.argv)
    assert ('Never call them' in (start['params'].get('baseInstructions') or ''))==(not talks)==('skills.include_instructions=false' in sys.argv)
    emit({'id':2,'result':{'thread':{'id':'t'},'approvalPolicy':'never','sandbox':{'type':'readOnly','networkAccess':False}}})
    turn=read()['params']
    assert turn['effort']=='high'
    asked=''.join(x.get('text','') for x in turn['input'])
    emit({'id':3,'result':{'turn':{'id':'u'}}})
    if listed:
        # Codex reads the list again for every request, long after the thread has opened.
        time.sleep(.2)
        assert Path(json.loads(listed)).is_file(),'the model list was removed too early'
        if (root/'scenario').read_text()=='solo-login':
            emit({'method':'turn/completed','params':{'threadId':'t','turn':{'id':'u','status':'failed','error':{'message':'401 Unauthorized: not logged in','codexErrorInfo':'other'}}}})
            sys.exit(0)
        if (root/'scenario').read_text()=='solo-late':
            (root/'refused').touch()
            emit({'method':'turn/completed','params':{'threadId':'t','turn':{'id':'u','status':'failed','error':{'message':'failed to load workspace requirements: No such file or directory (os error 2)','codexErrorInfo':'other'}}}})
            sys.exit(0)
elif name=='claude' and '-p' not in sys.argv: sys.exit(2)
elif name=='agy' and sys.argv[sys.argv.index('--input-format')+1]!='stream-json': sys.exit(2)
mode=(root/'scenario').read_text()
log=root/'requests'
prior=log.read_text().splitlines() if log.exists() else []
with log.open('a') as out:print(name,file=out)
if mode.startswith('solo') and name!='codex':
    assert sys.argv[sys.argv.index('--model')+1]==('gemini-test-high' if name=='agy' else 'sonnet')
    assert sys.argv[sys.argv.index('--effort')+1]=='high'
if mode in ('solo-file','shell-single','shell-asked','shell-refused','shell-claimed','shell-stuck'): mode='shell'
if mode=='slides-single': mode='slides'
judged=None
if mode=='wanted':
    # The local rules do not see the wish in this request. The working AI is asked about it.
    if len(prior)<2:
        text=json.loads(sys.stdin.readline())['message']['content']
        assert name=='agy' and '"wanted_files":{"formats"' in text and ('does not deliver' in text)==bool(prior),text[-3000:]
    if prior: mode,prior,judged='slides',prior[1:],{'formats':['pptx'],'reason':'PPT를 원함'} if len(prior)==1 else None
late={'shell-refused':1,'shell-claimed':2,'shell-stuck':99}.get((root/'scenario').read_text(),0)
if mode in ('repeat','repair','format','inline'):
    prompt=' '.join(sys.argv)
    if name=='claude':
        # Process arguments are visible to other users of the Mac.
        assert '"disableAllHooks":true' in prompt and 'Return' not in prompt
        prompt=json.loads(sys.stdin.readline())['message']['content'][-1]['text']
    elif name=='agy':
        assert 'Return' not in prompt
        message=json.loads(sys.stdin.readline())
        assert message['event']=='user'
        prompt=message['message']['content']
    answer='```python\n# 간단한 답변\ndef twice(n):\n    return n*2\n```'
    if 'You are the second AI' in prompt:
        assert 'Reject false claims that this review was unavailable' in prompt
        bad='n+1' in prompt and 'n*2' not in prompt
        action=dict(review_ok=not bad,checks=['name matches'],remaining=['counterexample twice(3) should yield 6'] if bad else [],advisory=[])
    elif not prior:
        assert 'Independent AI review happens after your answer' in prompt
        assert 'runner handles independent review after submission' in prompt
        if mode in ('repair','repeat'): answer=answer.replace('n*2','#'+'z'*640+'late_marker\n    return n+1')
        if mode=='format': answer='extra prose\n'+answer
        action={'tool':'answer','summary':answer}
    else:
        if mode in ('repair','repeat'):
            assert 'late_marker' in prompt and 'counterexample twice(3)' in prompt and 'name matches' in prompt
        if mode=='repeat' and len(prior)==2:
            answer=answer.replace('n*2','#'+'z'*640+'late_marker\n    return n+1')
        if mode=='format': assert 'nonempty fenced' in prompt
        action={'tool':'answer','summary':answer}
elif mode=='permission':
    action={'tool':'github','method':'GET','path':'user','body':{},'summary':'계정 확인'}
elif mode=='delegate' and not prior:
    # Manual permission: built-in search is refused and no AI is called for it.
    action={'tool':'delegate','provider':'CLAUDE','features':['search'],'task':'찾아봐','summary':'검색'}
elif mode=='delegate' and len(prior)==1:
    action={'tool':'delegate','provider':'CLAUDE','features':['agents','files'],'task':'두 값을 나눠 확인해','summary':'값 확인'}
elif mode=='delegate' and len(prior)==2:
    at=sys.argv.index
    assert name=='claude' and sys.argv[at('--tools')+1]=='Agent,Read,Glob,Grep'==sys.argv[at('--allowedTools')+1]
    assert '--restricted' in sys.argv and sys.argv[at('--permission-mode')+1]=='dontAsk' and Path.cwd().name=='work'
    for i in ('1','2'):
        print(json.dumps({'type':'assistant','parent_tool_use_id':None,'message':{'content':[{'type':'tool_use','id':i,'name':'Agent','input':{'subagent_type':'Explore','description':'값 '+i}}]}}))
    print(json.dumps({'type':'user','parent_tool_use_id':None,'message':{'content':[{'type':'tool_result','tool_use_id':'1'}]}}))
    action={'summary':'확인한 값은 42','sources':[],'limits':''}
elif mode=='delegate':
    text=json.loads(sys.stdin.readline())['message']['content']
    assert name=='agy' and '확인한 값은 42' in text and 'not allowed in the current permission mode' in text
    action={'tool':'finish','summary':'총합은 42입니다.','files':[]}
elif mode=='parallel' and name=='claude':
    # Each of the first two parts answers only after it has seen the other one start.
    text=json.loads(sys.stdin.readline())['message']['content'][-1]['text']
    own=next(n for n in ('1','2','3') if f'구역 {n}' in text)
    if own=='3': sys.exit(1)
    (root/f'started-{own}').touch()
    end=time.monotonic()+10
    while not (root/f'started-{3-int(own)}').exists():
        assert time.monotonic()<end,'the parts ran one after the other'
        time.sleep(.02)
    action={'summary':f'구역 {own} 합계는 {own}0','sources':[],'limits':''}
elif mode=='parallel' and not prior:
    assert '"split":{"mode"' in json.loads(sys.stdin.readline())['message']['content']
    action={'tool':'delegate','summary':'구역별 확인','split':{'mode':'parallel','reason':'구역끼리 독립적임'},'parts':[
        {'provider':'CLAUDE','features':[],'task':f'구역 {n} 합계를 구해','summary':f'구역 {n}'} for n in (1,2,3)]}
elif mode=='parallel':
    text=json.loads(sys.stdin.readline())['message']['content']
    assert '구역 1 합계는 10' in text and '구역 2 합계는 20' in text and 'not_done' in text and '"split":{"mode"' not in text
    action={'tool':'finish','summary':'구역 1은 10, 구역 2는 20입니다. 구역 3은 확인하지 못했습니다.','files':[]}
elif mode=='solo-book':
    action={'tool':'finish','summary':'합계는 42입니다.','files':['sales.xlsx']} if prior else {
        'tool':'shell','command':(root/'deck-command').read_text(),'summary':'엑셀 작성'}
elif mode=='unwanted' and not prior:
    # The rules read a workbook here that the user does not want. Another AI has to agree.
    action={'tool':'answer','summary':'=SUM(B2:B10)을 쓰세요.','wanted_files':{'formats':[],'reason':'수식만 필요함'}}
elif mode=='unwanted':
    text=json.loads(sys.stdin.readline())['message']['content'][-1]['text']
    assert name=='claude' and '"formats_left_out"' in text and '수식만 필요함' in text,text[-3000:]
    action=dict(review_ok=True,checks=['SUM covers B2 to B10'],remaining=[],advisory=[])
elif mode=='slides' and not prior:
    action={'tool':'shell','command':(root/'deck-command').read_text(),'summary':'슬라이드 작성'}
elif mode=='slides' and len(prior)==1:
    action={'tool':'finish','summary':'합계는 42입니다.','files':['deck.pptx']}
elif mode=='slides':
    parts=json.loads(sys.stdin.readline())['message']['content']
    assert name=='claude' and [x['type'] for x in parts].count('image')==1,parts[-1]['text'][:200]
    assert 'approximate previews' in parts[-1]['text']
    action=dict(review_ok=True,checks=['Slide total is 42'],remaining=[],advisory=[],pages=[
        dict(id='file0.pptx.slides1',observation='One readable line with the total',fix='',impact='',suggestion='')])
elif (root/'scenario').read_text()=='shell-refused' and not prior:
    # Without native tools a real AI answered that it cannot create files.
    action={'tool':'blocked','summary':'이 실행 환경에서 파일을 저장할 수 있는 도구가 제공되지 않습니다.'}
elif late>1 and len(prior)<late:
    # A real AI claimed a saved file four times without running anything.
    text=sys.stdin.readline()
    assert not prior or ('Do not return finish now' in text and 'Return the command that does the work' in text)
    action={'tool':'finish','summary':'totals.csv 파일을 저장했습니다.','files':['totals.csv']}
elif mode=='shell' and len(prior)==late:
    action={'tool':'shell','command':'printf "id,total\\n1,42\\n" > totals.csv','summary':'합계 계산'}
elif mode=='shell' and len(prior)==late+1:
    action={'tool':'finish','summary':'총합은 42입니다.','files':['totals.csv']}
elif mode=='shell':
    action=dict(review_ok=True,checks=['CSV contains one row with value 42'],remaining=[],advisory=[])
else:
    action={'tool':'answer','summary':'간단한 답변입니다.'}
if (root/'scenario').read_text() in ('shell-single','shell-asked','slides-single','delegate','parallel') and action.get('tool'):
    action.update(handling=dict(hardest='합계 누락',self_check='원본과 대조',impact='low',open=[],mode='single',reason='한 값만 옮기는 작업'))
    if action['tool']=='finish': action['checked']='원본 42와 일치'
if judged: action['wanted_files']=judged
msg=json.dumps(action,ensure_ascii=False)
if mode=='unwrapped':
    msg='간단한 답변입니다.\n```python\ndef hours(m):\n    return m/60\n```'
if mode=='controls':
    msg='{"tool":"answer","summary":"간단한 답변입니다.\nsecond line",}'
if mode in ('solo-sheet','solo-right','solo-text'):
    # The start of the turn holds the prompt. The replies are those of a real model.
    n=len(prior)
    if n==2 and mode=='solo-sheet': assert 'not one complete JSON object' in asked,asked[-600:]
    if n==(3 if mode=='solo-sheet' else 2): assert '"current_reply":"취소한 A2와 중복된 A3를 뺐습니다."' in asked.replace('": "','":"'),asked[-900:]
    if n==3 and mode=='solo-sheet': assert '"value":"3900"' in asked.replace(' ','') and 'Work out the expected results' in asked,asked[-900:]
    for event in json.loads((root/'events').read_text()):
        if event.get('method')=='item/completed':event['params']['item']['text']=json.loads((root/'replies').read_text())[n]
        if event.get('method')!='item/agentMessage/delta':emit(event)
elif name=='codex':
    for event in json.loads((root/'events').read_text()):emit(event)
elif name=='agy':
    print(json.dumps({'event':'result','result':{'status':'SUCCESS','response':msg}}))
else:
    print(json.dumps({'type':'result','result':msg}))
'''

def deck_command():
    """A job command that writes a real deck. Job sandboxes cannot run Python below a temporary home."""
    from pptx import Presentation
    from pptx.util import Pt
    deck=Presentation()
    box=deck.slides.add_slide(deck.slide_layouts[6]).shapes.add_textbox(Pt(20),Pt(20),Pt(400),Pt(40))
    box.text_frame.text='합계 42'
    saved,packed=io.BytesIO(),io.BytesIO()
    deck.save(saved)
    with ZipFile(saved) as source, tarfile.open(fileobj=packed,mode='w:xz') as out:
        for name in source.namelist():
            entry=tarfile.TarInfo(name)
            entry.size=len(source.read(name))
            out.addfile(entry,io.BytesIO(source.read(name)))
    text=base64.b64encode(packed.getvalue()).decode()
    return f'printf %s {text} | base64 -D | tar xJf - && zip -qr deck.pptx "[Content_Types].xml" _rels docProps ppt && ls -l deck.pptx'

def book_command():
    """A job command that writes a real workbook. Its formulas have no stored results, as openpyxl leaves them."""
    from openpyxl import Workbook
    book,saved=Workbook(),io.BytesIO()
    for row in (['항목','값'],['가',20],['나',22],['합계','=SUM(B2:B3)']): book.active.append(row)
    book.save(saved)
    return f'printf %s {base64.b64encode(saved.getvalue()).decode()} | base64 -D > sales.xlsx && ls -l sales.xlsx'

def sheet_replies(right=False,text=False):
    '''A missing brace below a format name, then a blank row and sums that count excluded rows, then the correction.'''
    orders=[['구분','주문 ID','지역','금액(천원)','상태'],['주문','A1','북부',1200,'정상'],['주문','A2','남부',2100,'취소'],['주문','A3','북부',1350,'정상'],
            ['주문','A4','서부',880,'정상'],['주문','A3','북부',1350,'제외: 중복'],['주문','A5','남부',1750,'정상'],[]]
    def answer(formula,nested=False):
        sheets=[{'name':'주문 및 집계','rows':orders+[['매출',x,formula.format(row=9+n)] for n,x in enumerate(('북부','남부','서부'))]}]
        doc={'title':'지역별 매출 집계','theme':'marine',**({'xlsx':{'sheets':sheets}} if nested else {'sheets':sheets})}
        return json.dumps({'summary':'취소한 A2와 중복된 A3를 뺐습니다.','decisions':[],'remaining':[],'checks':[],'files':{'document.json':doc}},ensure_ascii=False)
    wrong,good='=SUMIF(C2:C7,B{row},D2:D7)','=SUMIFS(D2:D7,C2:C7,B{row},E2:E7,"정상")'
    start=json.dumps({'tool':'handoff','target':'document','formats':['xlsx'],'summary':'엑셀 작성'},ensure_ascii=False)
    # A needless apostrophe turns every formula into text.
    if text: return [start,answer("'"+good),answer(good)]
    # The check of the values finds nothing to change.
    if right: return [start,answer(good),json.dumps({'summary':'취소한 A2와 중복된 A3를 뺐습니다.','decisions':[],'remaining':[],'checks':[],'files':{}},ensure_ascii=False)]
    return [start,
            answer(wrong,True)[:-1],answer(wrong,True),answer(good)]

def test(home,edition,scenario):
    base=home/'.local/share'/edition
    base.mkdir(parents=True)
    bin_dir=home/'.local/bin'
    bin_dir.mkdir()
    result_root=home/('LidRelay-Local-Results' if edition=='lidrelay-local' else 'LidRelay-Results')
    result_root.mkdir()
    (base/'runs').mkdir()
    for path in Path.cwd().glob('*.py'):
        shutil.copyfile(path,base/path.name)
    python=base/'doc-runtime/bin/python'
    python.parent.mkdir(parents=True)
    shutil.copyfile(Path(sys.prefix)/"pyvenv.cfg", python.parent.parent/"pyvenv.cfg")
    if scenario in ('slides','slides-single','wanted','solo-sheet','solo-right','solo-text','solo-book'):
        # The preview runs in a sandbox that cannot follow links into another environment.
        for name in ('python','python3'):
            python.with_name(name).symlink_to(os.path.realpath(sys.executable))
        site=Path('lib')/f'python{sys.version_info.major}.{sys.version_info.minor}'/'site-packages'
        shutil.copytree(Path(sys.prefix)/site,python.parent.parent/site)
    else:
        python.symlink_to(sys.executable)
        (python.parent.parent/"lib").symlink_to(Path(sys.prefix)/"lib")
    (home/'scenario').write_text(scenario)
    if scenario in ('slides','slides-single','wanted'):
        (home/'deck-command').write_text(deck_command())
    if scenario=='solo-book':
        (home/'deck-command').write_text(book_command())
    for name in ['agy','codex','claude']:
        fake=bin_dir/name
        fake.write_text('#!'+sys.executable+'\n'+FAKE)
        fake.chmod(0o700)
    cli=base/'lidrelay-runner'
    shutil.copy2(sys.argv[1],cli)
    models=json.loads(Path('models.example.json').read_text())
    models['deep']['providers']=['CLAUDE','CLAUDE','ANTIGRAVITY','CLAUDE']
    models['economy']['providers']=['CLAUDE','CLAUDE','ANTIGRAVITY','CLAUDE']
    if scenario in ('slides','slides-single','wanted','unwanted','delegate','parallel','exchange','exchange-review'):
        # The fake Antigravity cannot open the preview, so Claude reviews.
        models['economy']['providers']=['ANTIGRAVITY','ANTIGRAVITY','CLAUDE','ANTIGRAVITY']
    if scenario in ('solo-gpt','solo-code','solo-late','solo-login','solo-sheet','solo-right','solo-text'):
        (home/'.codex').mkdir()
        (home/'.codex/models_cache.json').write_text('{"models":[{"slug":"gpt-test","tool_mode":"code_mode_only","apply_patch_tool_type":"freeform"}]}')
    if scenario in ('exchange','exchange-review'):
        (home/'.codex').mkdir()
        (home/'.codex/config.toml').write_text('[mcp_servers.own]\ncommand = "/bin/echo"\n')
        mine=home/'.gemini/config/mcp_config.json'
        mine.parent.mkdir(parents=True)
        mine.write_text('{"mcpServers":{"mine":{"command":"/bin/echo"}}}')
    (base/'models.json').write_text(json.dumps(models))
    env={'HOME':str(home),'LANG':'en_US.UTF-8','PATH':'/usr/bin:/bin'}
    def send(args,data):
        reply=subprocess.run(args,cwd=base,input=data,env=env,timeout=20,capture_output=True)
        assert reply.returncode==0,reply.stderr[:400]
        return json.loads(reply.stdout)
    def menu(route,**fields):
        return send([cli,'menu',route],json.dumps(fields).encode())
    solo={'solo-code':('CODEX','gpt-test','codex'),'solo-late':('CODEX','gpt-test','codex'),'solo-login':('CODEX','gpt-test','codex'),'solo-sheet':('CODEX','gpt-test','codex'),'solo-right':('CODEX','gpt-test','codex'),'solo-text':('CODEX','gpt-test','codex'),'solo-claude':('CLAUDE','sonnet','claude'), 'solo-gpt':('CODEX','gpt-test','codex'),
          'solo-gemini':('ANTIGRAVITY','gemini-test-high','agy'), 'solo-file':('ANTIGRAVITY','gemini-test-high','agy'), 'solo-book':('ANTIGRAVITY','gemini-test-high','agy')}.get(scenario)
    task='shell' if scenario in ('solo-file','shell-single','shell-asked','shell-refused','shell-claimed','shell-stuck') else 'slides' if scenario=='slides-single' else 'exchange' if scenario=='exchange-review' else 'direct' if solo or scenario in ('automatic','repeat','repair','format','inline','unwrapped','controls') else scenario
    req=dict(text={'direct':'안녕','permission':'GitHub 사용자 정보 확인','shell':'totals.csv 파일로 합계를 저장해줘',
        'slides':'합계를 PPT 1장으로 만들어줘','wanted':'두 값의 합계를 정리해줘. 파일은 PPT 생각하고 있어','unwanted':'파일로 만들 필요는 없고 엑셀 수식만 만들어줘','delegate':'두 값을 확인해서 합계를 알려줘','parallel':'세 구역의 합계를 확인해서 알려줘','exchange':'Claude, GPT, Gemini가 서로 대화해서 합계를 알려줘'}[task],
        requestID='b'*32,format='auto',profile='economy',permission='manual',files=[])
    if scenario=='shell-asked':
        # The user's wish for a review outranks the author's judgment.
        req['text']+='. 혼자 처리하지 말고 다른 AI가 교차 검토해줘'
    if scenario=='direct':
        req['options']=dict(goals=[],debate=False,tokenThreshold=25000)
    if scenario in ('repeat','repair','format','inline'):
        (base/'team-modes.json').write_text(json.dumps({'':'auto'}))
        req.update(text='Write a function twice(n) in Python to double n. Only one Python code block. Cross-check it with a second AI.')
    if scenario in ('automatic','unwrapped','controls'):
        (base/'team-modes.json').write_text(json.dumps({'':'auto'}))
        req.update(text='Write one Python 3 function, converting minutes to hours. Give only the code and no commentary.', profile='deep')
    if solo:
        key,model,tool=solo
        choice=dict(provider=key,model=model,effort='high')
        req.update(format='solo',options=dict(solo=choice),profile='deep')
        events=json.loads(Path('runner/tests/streams.json').read_text())
        stream=next(x['events'] for x in events if x['provider']=='CODEX')
        if scenario in ('solo-code','solo-late'):
            req['text']='Use two independent approaches to cross-check one Python function. One fenced python code block.'
            raw='간단한 답변입니다.\n```python\ndef twice(x):\n    return 2*x\n```'
            for event in stream:
                if event.get('method')=='item/completed':
                    event['params']['item']['text']=raw
            stream=[e for e in stream if e.get('method')!='item/agentMessage/delta']
        if scenario in ('solo-sheet','solo-right','solo-text'):
            req['text']='주문: A1 북부 1200 정상, A2 남부 2100 취소, A3 북부 1350 정상, A4 서부 880 정상, A3 북부 1350 정상(중복 입력), A5 남부 1750 정상. 취소와 중복을 뺀 지역별 매출을 수식이 살아 있는 엑셀 sales.xlsx로 만들어줘.'
            (home/'replies').write_text(json.dumps(sheet_replies(scenario=='solo-right',scenario=='solo-text')))
        if scenario=='solo-book':
            req['text']='합계를 수식이 살아 있는 엑셀 sales.xlsx 파일로 저장해줘'
        (home/'events').write_text(json.dumps(stream))
        catalog=menu('models',solo=True)
        if scenario=='solo-gemini':
            assert catalog['installed']==[key],catalog
        assert key in catalog.get('installed',[]),catalog
        assert 'high' in catalog['catalog'][key][model],catalog
        assert 'claude-test' not in catalog['catalog']['ANTIGRAVITY']
        assert catalog['geminiTitles']=={'gemini-pro-orchestrator':'Orchestrator (Carbon)'}
    if task=='shell':
        req['files']=[dict(name='amounts.py',bytes=9)]
    packet=b'MP2 '+json.dumps(req).encode()+b'\n'+(b'amount=42' if req['files'] else b'')
    sub=[python,'-I','-B','menu-submit.py']
    reply=send(sub,packet)
    assert reply.get('id'),reply
    ident=reply['id']
    assert send(sub,packet)['id']==ident
    path=base/'runs'/ident/'checkpoint.json'
    for _ in range(250):
        state=json.loads(path.read_text())
        if state['info']['status'] not in ('queued','running'):break
        time.sleep(.08)
    if scenario=='direct':
        assert state.get('tokenThreshold')==25000 and not state.get('mission')
    info=state['info']
    def diagnostic():
        return (info.get('status'),info.get('error'),info.get('agent_summary','')[:200],[{**x,'command':x.get('command','')[:200]} for x in state.get('steps',[])[:2]])
    if scenario in ('repeat','repair','format','inline'):
        assert info['status']=='agent_done' and info.get('independent_review'), (diagnostic(),info.get('dispatch'),info['stages'])
        assert not info.get('changes') and not state.get('mission')
        calls=(home/'requests').read_text().splitlines()
        assert len(calls)==dict(inline=2,format=3,repair=4,repeat=5)[scenario], (calls,diagnostic())
        assert 'n*2' in info['agent_summary'] and 'extra prose' not in info['agent_summary']
        assert calls[-2]!=calls[-1]
        if scenario=='repeat': assert state['repeat_count']==1
    if scenario in ('automatic','unwrapped','controls'):
        assert info['status']=='agent_done' and info.get('review_mode')=='direct', (diagnostic(),info.get('dispatch'),info['stages'])
        assert not info.get('independent_review') and not state.get('comparison_attempted')
        assert len((home/'requests').read_text().splitlines())==1
        if scenario=='unwrapped': assert 'return m/60' in info['agent_summary']
        if scenario=='controls': assert 'second line' in info['agent_summary']
    if scenario=='solo-login':
        # Another start cannot help without a login.
        assert info['status']=='failed' and info['error']=='로그인이 필요합니다.',diagnostic()
        assert (home/'starts').read_text().split()==['start'],diagnostic()
        print('PASS',edition,scenario,flush=True)
        return
    if scenario=='solo-book':
        from openpyxl import load_workbook
        files=list(result_root.rglob('sales.xlsx'))
        assert len(files)==1,(files,diagnostic())
        stored,live=(load_workbook(files[0],data_only=v).active['B4'].value for v in (True,False))
        assert (stored,live)==(42,'=SUM(B2:B3)'),(stored,live)
        print('PASS',edition,scenario,flush=True)
        return
    if scenario in ('solo-sheet','solo-right','solo-text'):
        assert info['final_answer']=='취소한 A2와 중복된 A3를 뺐습니다.',info['final_answer']
        from openpyxl import load_workbook
        assert info['status']=='review_required' and not info.get('independent_review'),diagnostic()
        assert (home/'requests').read_text().split()==['codex']*(4 if scenario=='solo-sheet' else 3),(diagnostic(),info['stages'])
        files=list(result_root.rglob('*.xlsx'))
        assert len(files)==1,files
        assert [f['name'] for f in menu('projects',action='timeline',thread=ident)['turns'][-1]['files']]==['sales.xlsx']
        sheet=load_workbook(files[0],data_only=True).active
        assert [sheet[f'C{n}'].value for n in (9,10,11)]==[2550,1750,880],[v for v in sheet.values]
        assert load_workbook(files[0]).active['C9'].value.startswith('=SUMIFS('),files
        print('PASS',edition,scenario,flush=True)
        return
    if scenario=='shell-stuck':
        assert info['status']=='tests_failed' and '반복' in info['agent_summary'],diagnostic()
        assert len((home/'requests').read_text().splitlines())==3,diagnostic()
        assert not list(result_root.rglob('totals.csv')),diagnostic()
        print('PASS',edition,scenario,flush=True)
        return
    if solo:
        assert info['status']=='agent_done' and info['review_mode']=='solo',diagnostic()
        assert '독립 검토를 완료하지' not in info['agent_summary']
        calls=(home/'requests').read_text().splitlines()
        assert set(calls)=={tool},calls
        assert state['model_policy']['solo']==choice,diagnostic()
        assert menu('projects',action='sync')['jobs'][0]['solo']==choice
    if scenario=='permission':
        assert info['status']=='awaiting_action',diagnostic()
        data=dict(action='deny',id=ident,text=state['pending']['nonce'])
        assert menu('action',**data)['ok']
        assert 'error' in menu('action',**data)
        assert not json.loads(path.read_text()).get('pending')
    elif task=='slides':
        # Three calls: write, finish and one review that covers the content and the screen.
        assert len((home/'requests').read_text().splitlines())==3,diagnostic()
        # The single run has the same three calls, but the last one looks only at the picture.
        alone=scenario=='slides-single'
        assert info['status']=='agent_done' and bool(info.get('independent_review'))!=alone,(diagnostic(),info.get('layout'))
        assert info.get('review_mode')==('single' if alone else None),info.get('review_mode')
        assert info['stages'][-1]['stage']==('시각 검토' if alone else '독립 검토'),info['stages'][-1]
        assert info['course']['mode']==('single' if alone else 'review'),info['course']
        assert info['visual_review']['samples']==['file0.pptx.slides1'],info['visual_review']
        assert state['deliverables']['formats']==['pptx'],state['deliverables']
        assert len(list(result_root.rglob('deck.pptx')))==1
    elif task=='wanted':
        # The first reply left the format open, so it was returned once.
        assert (home/'requests').read_text().split()==['agy','agy','agy','claude'],diagnostic()
        assert info['status']=='agent_done' and state['deliverables']=={'count':1,'formats':['pptx']},(diagnostic(),state['deliverables'])
        assert len(list(result_root.rglob('deck.pptx')))==1
    elif task=='unwanted':
        assert (home/'requests').read_text().split()==['agy','claude'],diagnostic()
        assert info['status']=='agent_done' and info['independent_review'] and state['deliverables']=={},(diagnostic(),state['deliverables'])
        assert info['wanted']['dropped']==['xlsx'],info['wanted']
    elif task=='delegate':
        assert (home/'requests').read_text().split()==['agy','agy','claude','agy'],diagnostic()
        assert info['status']=='agent_done' and state['delegated']==['CLAUDE'],diagnostic()
        part=[r for r in info['stages'] if r['stage']=='세부 작업']
        assert len(part)==1 and part[0]['status']=='ok' and part[0]['routing']=='세부 에이전트, 작업 폴더 읽기',info['stages']
        turn=menu('projects',action='timeline',thread=ident)['turns'][-1]
        assert [(a['provider'],a['task'],a['state']) for a in turn['agents']]==[('CLAUDE','값 1','ok'),('CLAUDE','값 2','ended')],turn['agents']
    elif task=='parallel':
        calls=(home/'requests').read_text().split()
        assert calls[0]==calls[-1]=='agy' and set(calls[1:-1])=={'claude'},(calls,diagnostic())
        assert info['status']=='agent_done' and state['delegated']==['CLAUDE']*3,diagnostic()
        part=[r for r in info['stages'] if r['stage']=='세부 작업']
        assert [(r['status'],r['routing']) for r in part]==[('ok','구역 1'),('ok','구역 2'),('failed','구역 3')],part
        assert (info['course']['split'],info['course']['split_reason'])==('parallel','구역끼리 독립적임'),info['course']
    elif task=='exchange':
        assert info['status']=='agent_done' and state['delegated']==['CLAUDE','CODEX','ANTIGRAVITY'],diagnostic()
        assert [r['status'] for r in info['stages'] if r['stage']=='세부 작업']==['ok']*3,info['stages']
        turn=menu('projects',action='timeline',thread=ident)['turns'][-1]
        assert sorted((m['from'],m['to'],m['text']) for m in turn['talk'])==[
            ('ANTIGRAVITY',['CLAUDE','CODEX'],'ANTIGRAVITY 합계 42'),('CLAUDE',['CODEX','ANTIGRAVITY'],'CLAUDE 합계 42'),
            ('CODEX',['CLAUDE','ANTIGRAVITY'],'CODEX 합계 42')],turn['talk']
        # With every AI in the exchange nobody can review. The record says so and claims no review.
        peers=scenario=='exchange-review'
        assert info['review_mode']==('peers' if peers else 'single') and info.get('independent_review') is None,info
        assert '독립 검토' not in info['agent_summary'],info['agent_summary']
        assert ('독립 검토는 하지 않았습니다' in turn.get('check','')) == peers,turn.get('check')
        servers=json.loads((home/'.gemini/config/mcp_config.json').read_text())['mcpServers']
        assert servers['mine']=={'command':'/bin/echo'} and servers['lidrelay_peers']=={'command':str(cli),'args':['peer']},servers
        assert json.loads((base/'agy-mcp-before.json').read_text())['mcpServers']=={'mine':{'command':'/bin/echo'}}
        # Outside an exchange the registered server offers nothing.
        quiet=subprocess.run([cli,'peer'],input=b'{"jsonrpc":"2.0","id":1,"method":"tools/list"}\n',env=env,capture_output=True,timeout=10)
        assert json.loads(quiet.stdout)['result']=={'tools':[]},quiet
    elif task=='shell':
        late={'shell-refused':1,'shell-claimed':2}.get(scenario,0)
        assert state['finished'] and len(state['steps'])==1+late,diagnostic()
        assert state['steps'][-1]['result']['exit']==0,diagnostic()
        # Without a judgment from the working AI the result is reviewed.
        reviewed=scenario in ('shell','shell-asked','shell-refused','shell-claimed')
        assert bool(info.get('independent_review'))==reviewed,diagnostic()
        assert info['status']=='agent_done',diagnostic()
        assert len((home/'requests').read_text().splitlines())==(3 if reviewed else 2)+late,diagnostic()
        if not solo:
            assert info['course']['mode']==('review' if reviewed else 'single'),info['course']
            assert info.get('review_mode')==(None if reviewed else 'single'),info
        assert len(info['changes'])==1,diagnostic()
        outputs=list(result_root.rglob('totals.csv'))
        assert len(outputs)==1 and outputs[0].read_bytes()==b'id,total\n1,42\n',outputs
    else:
        assert state['finished'] and ('완료' if scenario=='solo-gpt' else '간단한 답변') in info['agent_summary'],diagnostic()
    assert menu('projects',action='timeline',thread=ident)['turns'][-1]['id']==ident
    if scenario=='solo-claude':
        for intent in ('edit','aside'):
            result=menu('plan',intent=intent,text='Short response',context='Selection',profile='solo',solo=choice)
            assert result.get('provider')=='CLAUDE' and result.get('summary'),result
        for vote,expected in [('up',1),('down',-1),('clear',None)]:
            assert menu('projects',action='rate',run=ident,vote=vote).get('ok')
            turn=menu('projects',action='timeline',thread=ident)['turns'][-1]
            assert turn.get('rating')==expected
        print('PASS edit, aside and reversible preference',edition,flush=True)
    if scenario in ('solo-code','solo-late'):
        assert (home/'refused').exists()
        assert (home/'starts').read_text().split()==['start']*2,diagnostic()
        if scenario=='solo-late':
            # The record keeps the reason that the first attempt gave.
            assert 'failed to load workspace requirements' in info['stages'][0]['cause'],info['stages']
        assert calls==['codex'] and 'return 2*x' in info['agent_summary'],diagnostic()
    elif solo and task=='direct':
        row=dict(action='enqueueSolo',thread=ident,parent=ident,request='a'*32,
                 text='짧게 답해줘',profile='deep',mode='after')
        assert menu('projects',**row).get('error')
        row['solo']=json.dumps(choice)
        assert menu('projects',**row).get('ok')
        for _ in range(250):
            other=[p for p in (base/'runs').glob('*/checkpoint.json') if p!=path]
            if len(other)==1:
                followup=json.loads(other[0].read_text())
                if followup.get('finished'):break
            time.sleep(.08)
        else:
            raise AssertionError('Solo follow-up did not complete')
        assert followup['info']['status']=='agent_done'
        assert followup['model_policy']['solo']==choice
        requests=(home/'requests').read_text().splitlines()
        assert len(requests)>len(calls) and set(requests)=={tool},requests
        print('PASS queued solo',edition,scenario,flush=True)
    end=time.monotonic()+5
    while left:=list(base.rglob('.models.json')):
        assert time.monotonic()<end,left
        time.sleep(.05)
    print('PASS',edition,scenario,flush=True)

with tempfile.TemporaryDirectory() as tmp:
    for variant in sys.argv[2:] or ['lidrelay','lidrelay-local']:
        for mode in ['solo-code','solo-late','solo-login','solo-sheet','solo-right','solo-text','solo-book','unwrapped','controls','repeat','repair','format','inline','automatic','direct','permission','shell','shell-single','shell-asked','shell-refused','shell-claimed','shell-stuck','slides','slides-single','wanted','unwanted','delegate','parallel','exchange','exchange-review','solo-gemini','solo-claude','solo-gpt','solo-file']:
            if (only:=os.environ.get('LIDRELAY_ONLY')) and mode not in only.split(','): continue
            test(Path(tmp).resolve()/variant/mode,variant,mode)
