require 'tmpdir'
require 'fileutils'
require 'digest'
require 'json'
require_relative '../projects'
RUN_PATTERN=/\Adev-\d{8}-\d{6}-[a-f0-9]{6}\z/ unless defined?(RUN_PATTERN)
SECRET=/fake-secret-marker/
CYCLE_LIMITS={'balanced'=>2}
def snapshot(id); @old end
def result_snapshot(s); s end
def revision_checkpoint(old,parent,id,text); {'kind'=>'document','info'=>{}} end
Dir.mktmpdir do |t|
 Object.const_set(:BASE,File.realpath(t))
 parent='dev-20260101-000000-123abc'
 prior=File.join(BASE,'runs',parent,'refs')
 job=File.join(BASE,'next')
 fresh=File.join(job,'refs')
 make=lambda do |dir,size,prefix|
  FileUtils.mkdir_p(dir)
  b=prefix * size
  File.binwrite(File.join(dir,'V1.jpg'),b)
  manifest=JSON.generate({'images'=>[{'id'=>'V1','source'=>'R1 figure','sha256'=>Digest::SHA256.hexdigest(b)}],'items'=>[{'id'=>'R1','name'=>prefix,'text'=>'x'}],'omitted'=>0})
  File.binwrite(File.join(dir,'manifest.json'),manifest)
  Digest::SHA256.hexdigest(manifest)
 end
 @old={'task'=>'old','finished'=>true,'refs_digest'=>make.call(prior,18*1024*1024,'a')}
 make.call(fresh,8*1024*1024,'b')
 n=continue_project({'info'=>{'run_id'=>'new'},'profile'=>'balanced'},job,parent,'continue')
 m=JSON.parse(File.read(File.join(fresh,'manifest.json')))
 raise m.inspect unless m['omitted']==1 && m['images'].size==1 && m['items'].size==2 && m['images'][0]['source']=='R2 figure'
 puts 'PASS oversize follow-up retained both texts and newest visual'
end
