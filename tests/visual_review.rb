require_relative '../lidrelay'
require 'minitest/autorun'
class VisualEvidenceTest < Minitest::Test
  def setup
    @s={'task'=>'PDF 자료','info'=>{'stages'=>[],'cycle'=>1},'quota'=>{},'model_policy'=>ModelSettings.defaults['balanced']}
    @paths=['file0.pdf.p2.preview.png','file1.pdf.p7.preview.png']
    @rows=@paths.map{|path|{'id'=>path.sub('.preview.png',''),'observation'=>'The text is readable.','fix'=>''}}
  end

  def observe(rows)
    VisualReview.inspect_samples(@s,'unused',@paths,{'CODEX'=>'test'}) do |prompt,paths|
      assert_equal @paths,paths
      assert_includes prompt,'file1.pdf.p7'
      {'pages'=>rows}
    end
  end

  def test_review_matches_files_to_current_sample_order
    @s['review_media']=['second.PDF','first.pdf']
    VisualReview.inspect_samples(@s,'unused',@paths,{'CODEX'=>'test'}) do |prompt,_|
      assert_equal({'file0.pdf.p2'=>'second.PDF','file1.pdf.p7'=>'first.pdf'},JSON.parse(prompt.lines.last)['sample_files'])
      {'pages'=>@rows}
    end
  end

  def test_all_samples_required
    [[],@rows.reverse,@rows.take(1),[nil,nil]].each do |pages|
      assert_equal 'unavailable',observe(pages)['state']
    end
    assert_equal 'checked',observe(@rows)['state']
    refute @s['info']['independent_review']
    assert_nil VisualReview.inspect_samples(@s,'unused',[])
    refute @s['info'].key?('visual_review')
  end

  def test_material_defect_survives_approval
    @rows.last['fix']='restore the missing circuit'
    report=observe(@rows)
    verdict={'review_ok'=>true,'remaining'=>[]}
    VisualReview.apply(report,verdict)
    refute verdict['review_ok']
    assert_equal ['file1.pdf.p7 restore the missing circuit'],verdict['remaining']
    assert_equal 'revise',report['state']
  end

  def test_skip_preserves_review_budget
    @s['mission']={'used'=>7,'limit'=>8,'deadline'=>Time.now.to_i+300}
    assert_equal 'unavailable',observe(@rows)['state']
    assert_empty @s['info']['stages']
    @s.delete('mission')
    @s['quota']['CODEX']='limit'
    assert_equal 'unavailable',observe(@rows)['state']
    assert_empty @s['info']['stages']
  end

  def test_only_verified_assets_enter_workspace
    Dir.mktmpdir do |job|
      work=File.join(job,'work')
      Dir.mkdir(work)
      Dir.mkdir(File.join(job,'refs'))
      File.write(File.join(job,'refs/V1.jpg'),'sample')
      row={'id'=>'V1','sha256'=>Digest::SHA256.hexdigest('sample')}
      assert_raises(RuntimeError){VisualReview.stage_refs(job,work,[row.merge('sha256'=>'bad')])}
      VisualReview.stage_refs(job,work,[row,row.merge('id'=>'../V1')])
      assert_equal 'sample',File.read(File.join(work,'.lr-V1.jpg'))
      assert_equal 1,JSON.parse(File.read(File.join(work,'.lr-visuals.json'))).size
      refute agent_path?('.lr-V1.jpg')
    end
  end
end

class WorkspaceRecoveryTest < Minitest::Test
  # Isolate the recovery path from the macOS renderer and actual publication.
  def inspect_outputs(*)
    yield 'opened',[]
  end

  def publish(*)
    @published=true
  end

  def test_unreviewed_recovery_does_not_inherit_another_candidates_evidence
    Dir.mktmpdir do |tmp|
      job=File.realpath(tmp)
      Dir.mkdir(File.join(job,'work'))
      File.binwrite(File.join(job,'work','sample.pdf'),'new candidate')
      info={'visual_review'=>{'state'=>'checked'},'layout'=>'8 pages checked',
            'independent_review'=>true,'review_fixes'=>['stale issue'],'review_checks'=>['old']}
      s={'steps'=>[{'tool'=>'shell','result'=>{'exit'=>0}}],'info'=>info,
         'deliverables'=>{'names'=>['sample.pdf'],'formats'=>['pdf'],'count'=>1},
         'answer_candidate'=>'stale summary'}
      assert recover_draft(s,job)
      assert @published
      assert_equal 'review_incomplete',info['status']
      refute info['independent_review']
      assert_equal 'unavailable',info.dig('visual_review','state')
      assert_equal '시각 검토 미완료',info['layout']
      assert_empty info['review_fixes']
      refute info.key?('review_checks')
      refute_includes info['agent_summary'],'stale'
    end
  end
end
