"""Exercise the installed CLI bridge and renderer with synthetic input and offline CLIs."""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

FAKE = r'''
import json,sys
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
    emit({'id':2,'result':{'thread':{'id':'t'},'approvalPolicy':'never','sandbox':{'type':'readOnly','networkAccess':False}}})
    assert read()['params']['effort']=='high'
    emit({'id':3,'result':{'turn':{'id':'u'}}})
elif name=='claude' and '-p' not in sys.argv: sys.exit(2)
elif name=='agy' and sys.argv[sys.argv.index('--input-format')+1]!='stream-json': sys.exit(2)
mode=(root/'scenario').read_text()
log=root/'requests'
prior=log.read_text().splitlines() if log.exists() else []
with log.open('a') as out:print(name,file=out)
if mode.startswith('solo') and name!='codex':
    assert sys.argv[sys.argv.index('--model')+1]==('gemini-test-high' if name=='agy' else 'sonnet')
    assert sys.argv[sys.argv.index('--effort')+1]=='high'
if mode=='solo-file': mode='shell'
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
elif mode=='shell' and not prior:
    action={'tool':'shell','command':'printf "id,total\\n1,42\\n" > totals.csv','summary':'합계 계산'}
elif mode=='shell' and len(prior)==1:
    action={'tool':'finish','summary':'총합은 42입니다.','files':['totals.csv']}
elif mode=='shell':
    action=dict(review_ok=True,checks=['CSV contains one row with value 42'],remaining=[],advisory=[])
else:
    action={'tool':'answer','summary':'간단한 답변입니다.'}
msg=json.dumps(action,ensure_ascii=False)
if mode=='unwrapped':
    msg='간단한 답변입니다.\n```python\ndef hours(m):\n    return m/60\n```'
if mode=='controls':
    msg='{"tool":"answer","summary":"간단한 답변입니다.\nsecond line",}'
if name=='codex':
    for event in json.loads((root/'events').read_text()):emit(event)
elif name=='agy':
    print(json.dumps({'event':'result','result':{'status':'SUCCESS','response':msg}}))
else:
    print(json.dumps({'type':'result','result':msg}))
'''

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
    python.symlink_to(sys.executable)
    shutil.copyfile(Path(sys.prefix)/"pyvenv.cfg", python.parent.parent/"pyvenv.cfg")
    (python.parent.parent/"lib").symlink_to(Path(sys.prefix)/"lib")
    (home/'scenario').write_text(scenario)
    for name in ['agy','codex','claude']:
        fake=bin_dir/name
        fake.write_text('#!'+sys.executable+'\n'+FAKE)
        fake.chmod(0o700)
    cli=base/'lidrelay-runner'
    shutil.copy2(sys.argv[1],cli)
    models=json.loads(Path('models.example.json').read_text())
    models['deep']['providers']=['CLAUDE','CLAUDE','ANTIGRAVITY','CLAUDE']
    models['economy']['providers']=['CLAUDE','CLAUDE','ANTIGRAVITY','CLAUDE']
    (base/'models.json').write_text(json.dumps(models))
    env={'HOME':str(home),'LANG':'en_US.UTF-8','PATH':'/usr/bin:/bin'}
    def send(args,data):
        reply=subprocess.run(args,cwd=base,input=data,env=env,timeout=20,capture_output=True)
        assert reply.returncode==0,reply.stderr[:400]
        return json.loads(reply.stdout)
    def menu(route,**fields):
        return send([cli,'menu',route],json.dumps(fields).encode())
    solo={'solo-code':('CODEX','gpt-test','codex'),'solo-claude':('CLAUDE','sonnet','claude'), 'solo-gpt':('CODEX','gpt-test','codex'),
          'solo-gemini':('ANTIGRAVITY','gemini-test-high','agy'), 'solo-file':('ANTIGRAVITY','gemini-test-high','agy')}.get(scenario)
    task='shell' if scenario=='solo-file' else 'direct' if solo or scenario in ('automatic','repeat','repair','format','inline','unwrapped','controls') else scenario
    req=dict(text={'direct':'안녕','permission':'GitHub 사용자 정보 확인','shell':'totals.csv 파일로 합계를 저장해줘'}[task],
        requestID='b'*32,format='auto',profile='economy',permission='manual',files=[])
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
        if scenario=='solo-code':
            req['text']='Use two independent approaches to cross-check one Python function. One fenced python code block.'
            raw='간단한 답변입니다.\n```python\ndef twice(x):\n    return 2*x\n```'
            for event in stream:
                if event.get('method')=='item/completed':
                    event['params']['item']['text']=raw
            stream=[e for e in stream if e.get('method')!='item/agentMessage/delta']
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
        return (info.get('status'),info.get('error'),info.get('agent_summary','')[:200],state.get('steps',[])[:2])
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
    elif task=='shell':
        assert state['finished'] and len(state['steps'])==1,diagnostic()
        assert state['steps'][0]['result']['exit']==0,diagnostic()
        assert bool(info.get('independent_review')) == (not solo),diagnostic()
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
    if scenario=='solo-code':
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
    print('PASS',edition,scenario,flush=True)

with tempfile.TemporaryDirectory() as tmp:
    for variant in ['lidrelay','lidrelay-local']:
        for mode in ['solo-code','unwrapped','controls','repeat','repair','format','inline','automatic','direct','permission','shell','solo-gemini','solo-claude','solo-gpt','solo-file']:
            test(Path(tmp).resolve()/variant/mode,variant,mode)
