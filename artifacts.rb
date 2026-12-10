# Resolve against the published manifest, never a path supplied by the client.
def artifact_base(db,head,folder,ref)
  root=db.fetch('runs').fetch(head)
  id=ref.fetch('run')
  raise '다른 프로젝트 또는 대화의 결과입니다.' unless RUN_PATTERN.match?(id) && db['runs'][id]==root && db['threads'][root]['folder']==folder
  state=snapshot(id)
  raise '완료된 결과를 선택하세요.' unless state['finished']
  key=ref.fetch('key')
  digest=ref.fetch('sha')
  info=state.fetch('info')
  document=info['mode']=='document'
  raise '잘못된 파일입니다.' unless key.is_a?(String) && key.bytesize<=1024 && key.split('/',-1).none?{|s|s.empty? || s.start_with?('.') || s.include?("\\")}
  dir=result_path(id)
  manifest=File.join(dir,'run.json')
  raise '결과 경로 오류' unless File.realpath(manifest)==manifest
  data=JSON.parse(File.read(manifest))
  expected=data.fetch(document ? 'artifacts':'changes').fetch(key)
  path=File.join(dir,document ? key : "changes/#{key}")
  raise '결과가 바뀌었거나 삭제됐습니다.' unless data['run_id']==id && expected==digest && File.file?(path) && File.realpath(path)==path && Digest::SHA256.file(path).hexdigest==expected
  id
rescue KeyError,TypeError,SystemCallError,JSON::ParserError
  raise '결과 버전을 다시 선택하세요.'
end
