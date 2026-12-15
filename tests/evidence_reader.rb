require 'tmpdir'
require 'minitest/autorun'
require_relative '../lidrelay'
class EvidenceReaderTest < Minitest::Test
  def setup
    @dir=File.realpath(Dir.mktmpdir)
    refs=File.join(@dir,'refs')
    Dir.mkdir(refs)
    @file=File.join(refs,'R2')
    File.write(@file,"one\n둘\nthree\n")
    items=[{id:'R1',name:'first',text:"one\ntwo\n"}, {id:'R2',name:'second',stored:Digest::SHA256.file(@file).hexdigest}]
    manifest=JSON.generate(items:items)
    File.write(File.join(refs,'manifest.json'),manifest)
    @s={'task'=>'전체 확인','refs_digest'=>Digest::SHA256.hexdigest(manifest),'info'=>{'references'=>{'ids'=>%w[R1 R2],'visuals'=>[['V1','R1 page 1']]}}}
  end
  def teardown
    FileUtils.remove_entry_secure(@dir)
  end
  def test_access
    assert_equal '2  two',EvidenceReader.read(@s,@dir,'R1',2)[:text]
    assert_equal "2  둘\n3  three",EvidenceReader.read(@s,@dir,'R2',2)[:text]
    assert_equal 2,EvidenceReader.read(@s,@dir,'R2',1,5)[:nextLine]
    assert_raises(ArgumentError){EvidenceReader.read(@s,@dir,'../R1',1)}
    File.write(@file,'different')
    assert_raises(RuntimeError){EvidenceReader.read(@s,@dir,'R2',1)}
    assert_raises(RuntimeError){EvidenceReader.read(@s,@dir,'R1',3)}
  end
  def test_missing
    assert_equal ['R2:L2'],EvidenceReader.citations(@s,'@R2:L2 @R2:L2 @R9:L7')
    assert_equal ['R2'],EvidenceReader.gaps(@s,'')['uncited']
    assert_equal ['V1'],EvidenceReader.gaps(@s,'@R2:L2')['visuals_without_notes']
    @s['observed_visuals']=['V1']
    assert_nil EvidenceReader.gaps(@s,'@R2:L2')
    @s['coverage_retry']=true
    assert_nil EvidenceReader.gaps(@s,'')
  end
end
