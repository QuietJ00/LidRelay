require_relative '../lidrelay'
require_relative '../menu-review'
require 'minitest/autorun'

class AttachmentReviewTest < Minitest::Test
  def test_analysis_without_files
    [
      '검토하세요. slides/A.pptx와 B.pptx의 본문, A.md와 B.md를 읽고 세 PDF와 data를 대조하세요. 한국어로 작성하세요.',
      'CSV로 저장된 데이터와 결과.xlsx를 분석해서 표로 작성해',
      '이 문서 검토 후 PDF 파일로 만들지 마세요',
      'Give feedback on the formulas in model.xlsx',
      'Write up errors you find in report.pdf',
      'Write notes comparing a.csv to b.csv',
      'Write a comparison of a.pdf and b.pdf',
      'Give me a summary of report.pdf',
      'Check the errors in PDF and give feedback',
      'Compare draft.docx and notes.txt and give feedback',
      'Review the PDF, PPTX and Markdown files. Make a table in chat.',
      '이 이미지와 JSON을 검토하고 답변을 작성해'
    ].each{|text|assert_empty Deliverables.requirements(text),text}
  end

  def test_explicit_contract_still_required
    {
      '첨부한 ZIP과 PPTX를 검토하고 PDF와 DOCX로 만들어줘'=>%w[pdf docx],
      'Review the code and save the results to results.csv'=>['csv'],
      'Check data.xlsx and save the cleaned version as clean.xlsx'=>['xlsx'],
      'Review the PDF and write the conclusions to `findings.md`'=>['md'],
      'Compare a.csv and b.csv and export the merged dataset to final.json'=>['json'],
      '발표.pdf를 확인하고 검토 결과를 결과표.csv에 저장해줘'=>['csv'],
      'Summarize and give me a PDF'=>['pdf'],
      'Review draft.docx and create a new XLSX'=>['xlsx'],
      'Compare table.xlsx and export to CSV'=>['csv'],
      'PDF 분석해서 report.docx 만들어줘'=>['docx'],
      'Review slides.pptx and save as notes.pdf'=>['pdf'],
      '이미지 검토 후 PNG로 저장해줘'=>['png']
    }.each do |text,expected|
      contract=Deliverables.requirements(text)
      assert_equal expected,contract['formats'],text
      assert_raises(ArgumentError){Deliverables.validate!(contract,[])}
    end
    assert_equal 2,Deliverables.requirements('PDF 두 개 분석하고 요약 PDF/문제 PDF 이렇게 두개로 만들어줘')['count']
  end

  def test_rolling_capture_and_progress
    buffer=AgentShell::Capture.new
    buffer.append("start".b)
    assert_equal 'start',buffer.text
    100.times{buffer.append(('가'*1200).b)}
    buffer.append('total=42'.b)
    assert_operator buffer.text.bytesize,:<=,6000
    assert_match(/start.*truncated.*total=42/m,buffer.text)
    steps=(1..32).map{|i|{'result'=>{'exit'=>0,'output'=>"evidence #{i}"}}}
    refute Quality.progressing?(steps,steps.last)
    assert Quality.progressing?(steps,{'result'=>{'exit'=>0,'output'=>'new'}})
    assert_equal 'evidence 1',Quality.observations({'steps'=>steps}).first['sample']
  end

  def test_image_reselection_uses_manifest_only
    images=(1..81).map{|i|{'id'=>"V#{i}"}}
    assert_equal 48,Quality.visual_batch(images,[]).size
    batch=Quality.visual_batch(images,[{'next_visuals'=>%w[V81 ../V3 V7 V81 V999]}])
    assert_equal %w[V81 V7],batch.map{|item|item['id']}
    s={}
    10.times{|i|Quality.remember_visuals(s,batch,"note #{i}")}
    assert_equal 5,s['image_notes'].size
    assert_equal 'note 0',s['image_notes'].first['note']
    Dir.mktmpdir do |tmp|
      job=File.realpath(tmp)
      Dir.mkdir(File.join(job,'refs'))
      file=File.join(job,'refs','V81.jpg')
      File.write(file,'abc')
      item=batch.first.merge('sha256'=>Digest::SHA256.file(file).hexdigest)
      assert_equal file,Quality.visual_path(job,item)
      File.write(file,'changed')
      assert_raises(RuntimeError){Quality.visual_path(job,item)}
      assert_raises(RuntimeError){Quality.visual_path(job,item.merge('id'=>'../V3'))}
    end
  end

  def test_multilingual_context_stays_bounded
    answer='검산 완료 '*2500
    steps=Array.new(9){{'tool'=>'shell','result'=>{'exit'=>0,'output'=>'계'*6000}}}
    data={'request'=>'분석','previous'=>steps}
    compact=Quality.planner_json(data)
    assert_operator compact.bytesize,:<=,105000
    assert_equal 6000,steps.first['result']['output'].size
    review={'answer'=>answer,'observations'=>Quality.observations({'steps'=>steps}),'evidence'=>'계'*40000}
    compact=Quality.evidence_json(review)
    assert_operator compact.bytesize,:<=,188000
    assert_equal answer,JSON.parse(compact)['answer']
    escaped={'request'=>'한'*9000,'goals'=>['x'*220000]}
    payload=Quality.evidence_json(escaped)
    assert_operator payload.bytesize,:<=,188000
    assert JSON.parse(payload)['partial_context']
    %w[analysis finish].each do |kind|
      state={'profile'=>'deep','info'=>{'cycle'=>26,'max_cycles'=>26}}
      Quality.extend_budget(state,kind)
      assert_equal 38,state['info']['max_cycles']
    end
  end

  def test_preserve_attempt_without_publishing_missing_files
    s={'info'=>{},'deliverables'=>{'formats'=>['pdf'],'count'=>1},'steps'=>[]}
    answer='long review '*1200
    assert_raises(ArgumentError){agent_publish(s,'unused',{'summary'=>answer,'files'=>[]})}
    assert_equal answer,s['attempted_answer']
    refute s['finished']
    refute s['info']['changes']
    s.merge!('deliverables'=>{},'answer_candidate'=>answer,'steps'=>[{'result'=>{'exit'=>0}}])
    assert close_with_answer(s,'unused')
    assert_equal answer,s['info']['agent_summary']
    refute s['info']['independent_review']
  end
end
