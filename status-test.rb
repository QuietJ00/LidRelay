# Regression tests for run-status.rb. Plain Ruby 2.6, no external access.
require_relative 'run-status'

FAILURES = []

def check(name, expected, actual)
  if expected == actual
    puts "PASS #{name}"
  else
    FAILURES << name
    puts "FAIL #{name}: expected #{expected.inspect}, got #{actual.inspect}"
  end
end

def run_with(info, extra = {})
  { 'info' => { 'status' => 'review_required' }.merge(info) }.merge(extra)
end

APPROVED_REVIEWED = { 'approved' => true, 'independent_review' => true }.freeze
UNDELIVERED_VISUAL = {
  'references' => { 'visuals' => ['mock.png'] },
  'stages' => [{ 'status' => 'ok', 'visual_input' => [] }]
}.freeze

# Pass-through and invalid input
check('nil input', nil, run_display_status(nil))
check('missing info', nil, run_display_status({ 'info' => 'x' }))
check('running passthrough', 'running', run_display_status({ 'info' => { 'status' => 'running' } }))

# Legacy verified runs without approval fields stay verified
check('legacy verified', 'verified',
      run_display_status({ 'info' => { 'status' => 'verified', 'verification' => 'passed' } }))
check('legacy verified with undelivered visual', 'verified',
      run_display_status({ 'info' => { 'status' => 'verified' }.merge(UNDELIVERED_VISUAL) }))
check('legacy verified with stale retry_tasks', 'verified',
      run_display_status({ 'info' => { 'status' => 'verified' }, 'retry_tasks' => ['old'] }))

# Verification failure
check('raw tests_failed', 'tests_failed', run_display_status(run_with('status' => 'tests_failed')))
check('failed verification', 'tests_failed',
      run_display_status(run_with(APPROVED_REVIEWED.merge('verification' => 'failed: 2 errors'))))
check('failed verification on legacy verified run', 'tests_failed',
      run_display_status(run_with('status' => 'verified', 'verification' => 'failed: 2 errors')))

# Approved + independent review
check('not run is ai_reviewed', 'ai_reviewed',
      run_display_status(run_with(APPROVED_REVIEWED.merge('verification' => 'not run'))))
check('not run with reason is ai_reviewed', 'ai_reviewed',
      run_display_status(run_with(APPROVED_REVIEWED.merge('verification' => 'not run: no test command'))))
check('empty verification is ai_reviewed', 'ai_reviewed',
      run_display_status(run_with(APPROVED_REVIEWED)))
check('passed is verified', 'verified',
      run_display_status(run_with(APPROVED_REVIEWED.merge('verification' => 'passed'))))
check('approved via top-level field', 'ai_reviewed',
      run_display_status(run_with({ 'independent_review' => true, 'verification' => 'not run' },
                                  'approved' => true)))
check('independent review incomplete', 'review_incomplete',
      run_display_status(run_with('approved' => true, 'verification' => 'passed')))
check('independent review incomplete with tests not run', 'review_incomplete',
      run_display_status(run_with('approved' => true, 'verification' => 'not run')))
check('approved with stale retry_tasks', 'ai_reviewed',
      run_display_status(run_with(APPROVED_REVIEWED.merge('verification' => 'not run'),
                                  'retry_tasks' => ['old'])))
check('unknown verification falls back to needs_user', 'needs_user',
      run_display_status(run_with(APPROVED_REVIEWED.merge('verification' => 'unknown'))))

# Fix requests: last cycle beats stale retry_tasks
check('stale retry_tasks resolved in last cycle', 'needs_user',
      run_display_status(run_with({ 'cycles' => [{ 'fixes' => ['a'] }, { 'fixes' => [] }] },
                                  'retry_tasks' => ['a'])))
check('last cycle fixes false or empty hash is not open', 'needs_user',
      run_display_status(run_with({ 'cycles' => [{ 'fixes' => false }] }, 'retry_tasks' => ['a'])))
check('last cycle fixes empty hash is not open', 'needs_user',
      run_display_status(run_with({ 'cycles' => [{ 'fixes' => {} }] }, 'retry_tasks' => ['a'])))
check('last cycle fixes open', 'needs_fix',
      run_display_status(run_with('cycles' => [{ 'fixes' => [] }, { 'fixes' => ['b'] }])))
check('legacy retry_tasks without cycles', 'needs_fix',
      run_display_status(run_with({}, 'retry_tasks' => ['a'])))
check('whitespace final_action falls back to open fixes', 'needs_fix',
      run_display_status(run_with('final_action' => '   ', 'cycles' => [{ 'fixes' => ['b'] }])))
check('final_action revise even if approved', 'needs_fix',
      run_display_status(run_with(APPROVED_REVIEWED.merge('final_action' => 'revise',
                                                          'verification' => 'passed'))))
check('final_action done on approved and verified run', 'verified',
      run_display_status(run_with(APPROVED_REVIEWED.merge('final_action' => 'done',
                                                          'verification' => 'passed'))))
check('final_action done ignores old fixes without approval', 'needs_user',
      run_display_status(run_with({ 'final_action' => 'done', 'cycles' => [{ 'fixes' => ['x'] }] },
                                  'retry_tasks' => ['x'])))

# User decisions
check('final_action needs_user', 'needs_user',
      run_display_status(run_with(APPROVED_REVIEWED.merge('final_action' => 'needs_user'))))
check('final_action blocked on legacy verified run', 'needs_user',
      run_display_status(run_with('status' => 'verified', 'final_action' => 'blocked')))
check('blocked verification', 'needs_user',
      run_display_status(run_with(APPROVED_REVIEWED.merge('verification' => 'blocked: no device'))))
check('user stop reason', 'needs_user',
      run_display_status(run_with(APPROVED_REVIEWED.merge('stop_reason' => RUN_DISPLAY_USER_STOP_REASON))))
check('undelivered visual on approved run', 'needs_user',
      run_display_status(run_with(APPROVED_REVIEWED.merge(UNDELIVERED_VISUAL))))
check('not approved', 'needs_user', run_display_status(run_with('approved' => false)))
check('raw verified explicitly unapproved', 'needs_user',
      run_display_status(run_with('status' => 'verified', 'approved' => false)))

# Input is never mutated
input = run_with(APPROVED_REVIEWED.merge('verification' => 'not run',
                                         'cycles' => [{ 'fixes' => ['a'] }]),
                 'retry_tasks' => ['a'])
snapshot = Marshal.load(Marshal.dump(input))
run_display_status(input)
check('input not mutated', snapshot, input)

# Interface
check('labels frozen', true, RUN_DISPLAY_LABELS.frozen?)
check('labels keys', %w[verified ai_reviewed review_incomplete needs_fix needs_user tests_failed].sort,
      RUN_DISPLAY_LABELS.keys.sort)

if FAILURES.empty?
  puts 'ALL PASS'
else
  puts "#{FAILURES.size} FAILED"
  exit 1
end
