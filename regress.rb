require_relative 'lidrelay'
base={'status'=>'review_required','approved'=>true,'independent_review'=>true,'verification'=>'not run: repository commands are not run automatically'}
[
  [{},'ai_reviewed'],[{'verification'=>'passed: checks'},'verified'],
  [{'verification'=>'failed: test'},'tests_failed'],[{'independent_review'=>false},'review_incomplete'],
  [{'approved'=>false,'final_action'=>'revise'},'needs_fix'],
  [{'approved'=>false,'final_action'=>'needs_user'},'needs_user'],
  [{'approved'=>false,'final_action'=>'blocked'},'needs_user'],
  [{'status'=>'running'},'running'],[{'status'=>'paused_quota'},'paused_quota'],
  [{'references'=>{'visuals'=>['V1']}},'needs_user'],
  [{'status'=>'verified','approved'=>nil,'verification'=>'passed: pilot'},'verified'],
  [{'cycles'=>[{'fixes'=>['test']}],'approved'=>false},'needs_fix']
].each do |attrs,target|
 s={'info'=>base.merge(attrs)}
 before=JSON.generate(s)
 raise [s,target,run_display_status(s)].inspect unless run_display_status(s)==target && JSON.generate(s)==before
end
puts "12 status checks PASS"
